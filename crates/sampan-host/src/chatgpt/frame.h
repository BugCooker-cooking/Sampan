// AppKit uses logical points from the bottom-left of the first screen.
// Accessibility uses the top-left of that same screen. Never scale by DPR.
#import <AppKit/AppKit.h>
#import <ApplicationServices/ApplicationServices.h>
#import <math.h>
#import <unistd.h>

static inline CGRect SPTopRect(NSRect r, CGFloat top) {
    return CGRectMake(NSMinX(r), top - NSMaxY(r), NSWidth(r), NSHeight(r));
}

static inline bool SPNear(CGRect a, CGRect b) {
    return fabs(a.origin.x - b.origin.x) <= 1 && fabs(a.origin.y - b.origin.y) <= 1 &&
           fabs(a.size.width - b.size.width) <= 1 && fabs(a.size.height - b.size.height) <= 1;
}

static inline AXError SPReadValue(AXUIElementRef window, CFStringRef name, AXValueType type, void *out) {
    CFTypeRef value = NULL;
    AXError result = AXUIElementCopyAttributeValue(window, name, &value);
    if (result == kAXErrorSuccess && (!value || CFGetTypeID(value) != AXValueGetTypeID() ||
                                     !AXValueGetValue((AXValueRef)value, type, out))) result = kAXErrorFailure;
    if (value) CFRelease(value);
    return result;
}

static inline AXError SPReadFrame(AXUIElementRef window, CGRect *out) {
    CGRect frame;
    AXError result = SPReadValue(window, kAXPositionAttribute, kAXValueCGPointType, &frame.origin);
    if (result == kAXErrorSuccess) result = SPReadValue(window, kAXSizeAttribute, kAXValueCGSizeType, &frame.size);
    if (result == kAXErrorSuccess) *out = frame;
    return result;
}

static inline bool SPFrame(AXUIElementRef window, CGRect *out) {
    return SPReadFrame(window, out) == kAXErrorSuccess;
}

// Only used as a veto for unsafe window states. A timeout is not an all-clear.
static inline bool SPFlag(AXUIElementRef window, CFStringRef name) {
    CFTypeRef value = NULL;
    AXError error = AXUIElementCopyAttributeValue(window, name, &value);
    bool veto = error == kAXErrorSuccess ? !value || !CFEqual(value, kCFBooleanFalse)
                                        : error != kAXErrorAttributeUnsupported;
    if (value) CFRelease(value);
    return veto;
}

// Retain the exact foreground document window, never a window title or a
// conversation. A modal, a minimized window or a full-screen Space is left alone.
static inline AXUIElementRef SPCopyWindow(pid_t pid) CF_RETURNS_RETAINED {
    AXUIElementRef app = AXUIElementCreateApplication(pid);
    if (!app) return NULL;
    AXUIElementSetMessagingTimeout(app, 0.6);
    CFTypeRef value = NULL;
    AXUIElementCopyAttributeValue(app, kAXFocusedWindowAttribute, &value);
    CFRelease(app);
    if (!value || CFGetTypeID(value) != AXUIElementGetTypeID()) {
        if (value) CFRelease(value);
        return NULL;
    }
    AXUIElementRef window = (AXUIElementRef)value;
    AXUIElementSetMessagingTimeout(window, 0.6);
    return window;
}

static inline bool SPMovable(AXUIElementRef window) {
    Boolean move = false, resize = false;
    CFTypeRef role = NULL;
    AXUIElementCopyAttributeValue(window, kAXSubroleAttribute, &role);
    bool standard = role && CFEqual(role, kAXStandardWindowSubrole);
    if (role) CFRelease(role);
    return standard && !SPFlag(window, kAXModalAttribute) && !SPFlag(window, CFSTR("AXFullScreen")) &&
           !SPFlag(window, kAXMinimizedAttribute) &&
           AXUIElementIsAttributeSettable(window, kAXPositionAttribute, &move) == kAXErrorSuccess && move &&
           AXUIElementIsAttributeSettable(window, kAXSizeAttribute, &resize) == kAXErrorSuccess && resize;
}

static inline bool SPSet(AXUIElementRef window, CFStringRef attr, AXValueType type, const void *value) {
    AXValueRef encoded = AXValueCreate(type, value);
    if (!encoded) return false;
    AXError result = AXUIElementSetAttributeValue(window, attr, encoded);
    CFRelease(encoded);
    return result == kAXErrorSuccess;
}

// An Electron window can acknowledge a write before the window server has
// finished animating it. Wait off the UI thread for several matching reads.
static inline bool SPStable(AXUIElementRef w, CGRect *rect) {
    CGRect last = CGRectNull, value;
    int stable = 0;
    for (int i=0; i<20; i++) {
        usleep(30000);
        if (!SPFrame(w, &value)) return false;
        stable = CGRectEqualToRect(last, value) ? stable+1 : 0;
        last = value;
        if (stable >= 3 && i >= 5) {
            *rect = value;
            return true;
        }
    }
    return false;
}

static inline bool SPSameSize(CGRect r, CGRect target) {
    return fabs(r.size.width-target.size.width)<.5 && fabs(r.size.height-target.size.height)<.5;
}

static inline bool SPSameOrigin(CGRect r, CGRect target) {
    return fabs(r.origin.x-target.origin.x)<.5 && fabs(r.origin.y-target.origin.y)<.5;
}

typedef enum { SPPlaced, SPRefused, SPUserMoved, SPUnknown } SPPlacement;
typedef bool (^SPAllowed)(void);

// Compare against the last *confirmed* frame just before every write. If
// another client or the user intervened, do not try to undo their adjustment.
static inline SPPlacement SPStep(AXUIElementRef window, CGRect *known, CGRect wanted,
                                 bool resize, SPAllowed allowed) {
    CGRect now;
    if (allowed && !allowed()) return SPRefused;
    if (SPFlag(window, kAXMinimizedAttribute) || SPFlag(window, CFSTR("AXFullScreen")) ||
        SPFlag(window, kAXModalAttribute)) return SPUserMoved;
    if (!SPFrame(window, &now)) return SPUnknown;
    if (!CGRectEqualToRect(now, *known)) return SPUserMoved;
    if (allowed && !allowed()) return SPRefused;
    bool written = resize ? SPSet(window, kAXSizeAttribute, kAXValueCGSizeType, &wanted.size)
                          : SPSet(window, kAXPositionAttribute, kAXValueCGPointType, &wanted.origin);
    if (!written) return SPRefused;
    if (!SPStable(window, &now)) return SPUnknown;
    if (!SPNear(now, wanted)) {
        // A rejected AX write may leave the window exactly as it was.
        return CGRectEqualToRect(now, *known) ? SPRefused : SPUserMoved;
    }
    *known = now;
    return SPPlaced;
}

// Shrink, move, then grow. This also works between screens of different sizes
// without forcing a window beyond its current desktop's visible frame.
static inline SPPlacement SPPlace(AXUIElementRef window, CGRect *known, CGRect target, SPAllowed allowed) {
    CGRect small = *known;
    small.size.width = fmin(known->size.width, target.size.width);
    small.size.height = fmin(known->size.height, target.size.height);
    if (!SPSameSize(*known, small)) {
        SPPlacement result = SPStep(window, known, small, true, allowed);
        if (result != SPPlaced) return result;
    }
    if (!SPSameOrigin(*known, target)) {
        CGRect moved = *known;
        moved.origin = target.origin;
        SPPlacement result = SPStep(window, known, moved, false, allowed);
        if (result != SPPlaced) return result;
    }
    if (!SPSameSize(*known, target)) return SPStep(window, known, target, true, allowed);
    return SPNear(*known, target) ? SPPlaced : SPRefused;
}
