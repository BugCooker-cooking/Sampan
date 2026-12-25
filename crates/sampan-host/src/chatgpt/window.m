// A *real* independently owned window. All input and rendering stay in ChatGPT.
// This code only uses public window state, not titles, contents, pixels, or AX
// descendants. It is linked only into the macOS desktop build.
#import "frame.h"

enum {
    SPMissing = 1, SPPermission, SPReady, SPStarting, SPSmall, SPSpace,
    SPUnavailable, SPLinked, SPMoved, SPDetached, SPRestoreFailed
};

typedef struct {
    AXUIElementRef window;
    pid_t pid;
    CGRect original;
    CGRect linked;
    bool respectMove;
    bool hostWasFront;
    bool covered;
} SPLease;

@interface SPChatRequest : NSObject
@property (atomic) BOOL cancelled;
@end
@implementation SPChatRequest
@end

void *sampan_chat_request(void) { return (__bridge_retained void *)[SPChatRequest new]; }
void sampan_chat_cancel(void *request) { ((__bridge SPChatRequest *)request).cancelled = YES; }
void sampan_chat_forget(void *request) { (void)CFBridgingRelease(request); }

static NSTimeInterval SPTime(void) { return NSProcessInfo.processInfo.systemUptime; }

static NSURL *SPBundleURL(void) {
    return [NSURL fileURLWithPath:@"/Applications/ChatGPT.app" isDirectory:YES];
}

static NSString *SPIdentifier(void) {
    NSURL *url = SPBundleURL();
    NSNumber *symlink = nil;
    if (![url getResourceValue:&symlink forKey:NSURLIsSymbolicLinkKey error:nil] || symlink.boolValue) return nil;
    NSString *ident = [NSBundle bundleWithURL:url].bundleIdentifier;
    if ([ident isEqualToString:@"com.openai.codex"] || [ident isEqualToString:@"com.openai.chat"]) return ident;
    return nil;
}

static NSRunningApplication *SPClient(bool *ambiguous) {
    NSString *identifier = SPIdentifier();
    if (!identifier) return nil;
    NSRunningApplication *matched = nil;
    for (NSRunningApplication *app in [NSRunningApplication runningApplicationsWithBundleIdentifier:identifier]) {
        if (app.terminated) continue;
        if (matched || ![app.bundleURL.path isEqualToString:SPBundleURL().path]) {
            *ambiguous = true;
            return nil;
        }
        matched = app;
    }
    return matched;
}

static int SPProbe(bool authorize) {
    if (!SPIdentifier()) return SPMissing;
    if (AXIsProcessTrusted()) return SPReady;
    if (authorize) {
        NSDictionary *options = @{(__bridge NSString *)kAXTrustedCheckOptionPrompt : @YES};
        AXIsProcessTrustedWithOptions((__bridge CFDictionaryRef)options);
    }
    return SPPermission;
}

int sampan_chat_probe(bool authorize) {
    @autoreleasepool { return SPProbe(authorize); }
}

// Read AppKit geometry on its main queue, before starting the background AX
// work. Closing an app must not wait for a synchronous main-queue dispatch.
static bool SPWait(dispatch_semaphore_t done, SPChatRequest *request, NSTimeInterval limit) {
    while (!request.cancelled && SPTime() < limit) {
        if (!dispatch_semaphore_wait(done, dispatch_time(DISPATCH_TIME_NOW, 40 * NSEC_PER_MSEC))) return true;
    }
    return false;
}

static int SPSlot(CGRect *out, SPChatRequest *request) {
    __block CGRect rect = CGRectZero;
    __block int status = SPUnavailable;
    dispatch_semaphore_t done = dispatch_semaphore_create(0);
    dispatch_async(dispatch_get_main_queue(), ^{
        NSWindow *window = NSApp.mainWindow;
        NSScreen *screen = window.screen;
        if (window && screen && NSApp.active && window.isOnActiveSpace && !window.miniaturized) {
            if ((window.styleMask & NSWindowStyleMaskFullScreen) != 0) {
                status = SPSpace;
            } else {
                CGRect frame = SPTopRect(window.frame, NSMaxY(NSScreen.screens.firstObject.frame));
                // Match the title bar and right review column in Companion.css.
                rect = CGRectMake(frame.origin.x + 6, frame.origin.y + 46,
                                  frame.size.width - 326, frame.size.height - 52);
                status = rect.size.width >= 720 && rect.size.height >= 500 ? SPReady : SPSmall;
            }
        }
        dispatch_semaphore_signal(done);
    });
    if (!SPWait(done, request, SPTime() + 2.0)) return SPUnavailable;
    *out = rect;
    return status;
}

static bool SPIsCurrent(AXUIElementRef window, pid_t pid) {
    AXUIElementRef current = SPCopyWindow(pid);
    bool same = current && CFEqual(window, current);
    if (current) CFRelease(current);
    return same;
}

// Only use window-server geometry for the selected process. A focused AX
// element may in fact live on another Space. Do not move it or switch Spaces.
static bool SPVisible(pid_t pid, CGRect frame) {
    NSArray *items = CFBridgingRelease(CGWindowListCopyWindowInfo(
        kCGWindowListOptionOnScreenOnly | kCGWindowListExcludeDesktopElements, kCGNullWindowID));
    unsigned matches = 0;
    for (NSDictionary *item in items) {
        if ([item[(__bridge NSString *)kCGWindowOwnerPID] intValue] != pid ||
            [item[(__bridge NSString *)kCGWindowLayer] intValue] != 0) continue;
        CGRect bounds;
        NSDictionary *box = item[(__bridge NSString *)kCGWindowBounds];
        if (box && CGRectMakeWithDictionaryRepresentation((__bridge CFDictionaryRef)box, &bounds) &&
            SPNear(bounds, frame)) matches++;
    }
    return matches == 1;
}

// A running app whose last window was closed needs an explicit reopen. Do
// not create another window if a minimized window or dialog still exists.
static bool SPHasNoWindows(pid_t pid) {
    AXUIElementRef app = AXUIElementCreateApplication(pid);
    if (!app) return false;
    AXUIElementSetMessagingTimeout(app, 0.5);
    CFIndex count = 0;
    AXError error = AXUIElementGetAttributeValueCount(app, kAXWindowsAttribute, &count);
    CFRelease(app);
    return error == kAXErrorSuccess && count == 0;
}

static bool SPForegroundIsOursOrClient(pid_t client) {
    pid_t front = NSWorkspace.sharedWorkspace.frontmostApplication.processIdentifier;
    return front == getpid() || front == client;
}

static int SPEnableClient(SPChatRequest *request, NSTimeInterval deadline) {
    bool ambiguous = false;
    NSRunningApplication *app = SPClient(&ambiguous);
    if (ambiguous) return SPUnavailable;
    if (request.cancelled || !SPForegroundIsOursOrClient(app.processIdentifier)) return SPDetached;
    if (app && app.hidden) {
        // unhide can return NO even when the window becomes visible on the
        // next turn of the main run loop. Verify the resulting state.
        [app unhide];
        NSTimeInterval until = fmin(deadline, SPTime() + 1.5);
        while (app.hidden && !request.cancelled && SPTime() < until) usleep(40000);
        if (request.cancelled) return SPDetached;
        if (app.hidden || app.terminated) return SPUnavailable;
    }
    if (app && (!app.finishedLaunching || !SPHasNoWindows(app.processIdentifier))) return SPReady;
    if (@available(macOS 10.15, *)) {
        if (request.cancelled || !SPForegroundIsOursOrClient(app.processIdentifier)) return SPDetached;
        dispatch_semaphore_t ready = dispatch_semaphore_create(0);
        NSWorkspaceOpenConfiguration *options = NSWorkspaceOpenConfiguration.configuration;
        options.createsNewApplicationInstance = NO;
        // Launch without stealing focus. The verified window is activated below.
        options.activates = NO;
        __block bool ok = false;
        [NSWorkspace.sharedWorkspace openApplicationAtURL:SPBundleURL() configuration:options
                                      completionHandler:^(NSRunningApplication *launched, NSError *error) {
            ok = launched && !error && [launched.bundleURL.path isEqualToString:SPBundleURL().path];
            dispatch_semaphore_signal(ready);
        }];
        if (!SPWait(ready, request, deadline)) return SPUnavailable;
        return ok ? SPReady : SPUnavailable;
    }
    return SPUnavailable;
}

static bool SPBringForward(NSRunningApplication *app, SPChatRequest *request) {
    if (request.cancelled || app.terminated || !SPForegroundIsOursOrClient(app.processIdentifier)) return false;
    if (!app.active) {
        dispatch_semaphore_t done = dispatch_semaphore_create(0);
        NSTimeInterval until = SPTime() + 1.0;
        dispatch_async(dispatch_get_main_queue(), ^{
            if (!request.cancelled && SPTime() < until && NSApp.active && !app.terminated) {
                if (@available(macOS 14.0, *)) [NSApp yieldActivationToApplication:app];
                [app activateWithOptions:0];
            }
            dispatch_semaphore_signal(done);
        });
        if (!SPWait(done, request, until)) return false;
    }
    for (int i = 0; !request.cancelled && i < 15; i++) {
        pid_t current = NSWorkspace.sharedWorkspace.frontmostApplication.processIdentifier;
        if (current == app.processIdentifier) return true;
        if (current != getpid()) break;
        usleep(40000);
    }
    return false;
}

static int SPRestore(SPLease *lease) {
    if (lease->respectMove) return SPMoved;
    if (!AXIsProcessTrusted()) return SPRestoreFailed;
    CGRect now;
    AXError read = SPReadFrame(lease->window, &now);
    if (read == kAXErrorCannotComplete) read = SPReadFrame(lease->window, &now);
    if (read == kAXErrorInvalidUIElement) return SPDetached;
    if (read != kAXErrorSuccess) return SPRestoreFailed;
    if (!CGRectEqualToRect(now, lease->linked)) return SPMoved;
    if (CGRectEqualToRect(now, lease->original)) return SPDetached;
    switch (SPPlace(lease->window, &now, lease->original, nil)) {
        case SPPlaced: return SPDetached;
        case SPUserMoved: return SPMoved;
        default: return SPRestoreFailed;
    }
}

static int SPAttach(SPChatRequest *request, SPLease **out) {
    int status = SPProbe(false);
    if (status != SPReady) return status;
    CGRect destination;
    status = SPSlot(&destination, request);
    if (status != SPReady) return status;
    NSTimeInterval deadline = SPTime() + 8.0;
    status = SPEnableClient(request, deadline);
    if (status != SPReady) return status;
    NSRunningApplication *app = nil;
    AXUIElementRef window = NULL;
    while (!request.cancelled && SPTime() < deadline && !window) {
        bool ambiguous = false;
        app = SPClient(&ambiguous);
        if (ambiguous) return SPUnavailable;
        if (app && app.finishedLaunching && !app.hidden) window = SPCopyWindow(app.processIdentifier);
        if (!window) usleep(100000);
    }
    if (!window) return SPUnavailable;

    CGRect before;
    if (SPFlag(window, CFSTR("AXFullScreen"))) {
        CFRelease(window);
        return SPSpace;
    }
    if (!SPMovable(window) || !SPFrame(window, &before) ||
        !SPForegroundIsOursOrClient(app.processIdentifier)) {
        CFRelease(window);
        return SPUnavailable;
    }
    // A newly launched app can publish its AX window a few frames before
    // it appears on screen. An off-Space window must remain untouched.
    for (int i = 0; !SPVisible(app.processIdentifier, before); i++) {
        if (request.cancelled || i >= 8 || SPTime() >= deadline) {
            CFRelease(window);
            return SPSpace;
        }
        usleep(50000);
        if (!SPFrame(window, &before)) {
            CFRelease(window);
            return SPUnavailable;
        }
    }
    SPLease *lease = calloc(1, sizeof(*lease));
    if (!lease) {
        CFRelease(window);
        return SPUnavailable;
    }
    lease->window = window;
    lease->pid = app.processIdentifier;
    lease->original = lease->linked = before;
    SPAllowed allowed = ^bool {
        return !request.cancelled && SPTime() < deadline + 2.0 &&
               SPForegroundIsOursOrClient(app.processIdentifier) && SPIsCurrent(window, app.processIdentifier);
    };
    SPPlacement result = SPPlace(window, &lease->linked, destination, allowed);
    if (result == SPPlaced && allowed() && SPVisible(lease->pid, lease->linked) &&
        SPBringForward(app, request) && !request.cancelled &&
        SPIsCurrent(window, lease->pid) && SPVisible(lease->pid, lease->linked)) {
        *out = lease;
        return SPLinked;
    }
    lease->respectMove = result == SPUserMoved;
    int restored = result == SPUnknown ? SPRestoreFailed : SPRestore(lease);
    CFRelease(window);
    free(lease);
    if (restored == SPRestoreFailed || restored == SPMoved) return restored;
    return request.cancelled ? SPDetached : SPUnavailable;
}

int sampan_chat_attach(void *request, void **result) {
    @autoreleasepool {
        *result = NULL;
        if (NSThread.isMainThread) return SPUnavailable;
        SPLease *lease = NULL;
        int status = SPAttach((__bridge SPChatRequest *)request, &lease);
        *result = lease;
        return status;
    }
}

int sampan_chat_check(void *pointer, bool covered, void *request) {
    @autoreleasepool {
        SPLease *lease = pointer;
        if (!lease || !AXIsProcessTrusted()) return SPDetached;
        NSRunningApplication *app = [NSRunningApplication runningApplicationWithProcessIdentifier:lease->pid];
        if (!app || app.terminated || ![app.bundleURL.path isEqualToString:SPBundleURL().path] || app.hidden)
            return SPDetached;
        CGRect now;
        if (!SPFrame(lease->window, &now)) return SPDetached;
        if (!CGRectEqualToRect(now, lease->linked) || SPFlag(lease->window, CFSTR("AXFullScreen")) ||
            SPFlag(lease->window, kAXMinimizedAttribute)) {
            lease->respectMove = true;
            return SPMoved;
        }
        if (app.active && !SPIsCurrent(lease->window, lease->pid)) return SPDetached;
        // A picker needs Sampan in front. On dismissal, only return focus to
        // the original window if the user hasn't switched apps or Spaces.
        bool resume = lease->covered && !covered;
        lease->covered = covered;
        if (covered) {
            lease->hostWasFront = false;
            return SPLinked;
        }
        if (resume && NSWorkspace.sharedWorkspace.frontmostApplication.processIdentifier == getpid() &&
            SPIsCurrent(lease->window, lease->pid) && SPVisible(lease->pid, now)) {
            SPBringForward(app, (__bridge SPChatRequest *)request);
        }
        // Fallback for a dropped focus event. A rapid Cmd-Tab round trip
        // should not end the pairing, so require two consecutive observations.
        bool front = NSWorkspace.sharedWorkspace.frontmostApplication.processIdentifier == getpid();
        if (front && lease->hostWasFront) return SPDetached;
        lease->hostWasFront = front;
        return SPLinked;
    }
}

int sampan_chat_release(void *pointer) {
    @autoreleasepool {
        SPLease *lease = pointer;
        if (!lease) return SPDetached;
        int status = SPRestore(lease);
        CFRelease(lease->window);
        free(lease);
        return status;
    }
}
