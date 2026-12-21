// Every picture in the interface, drawn for it: one grid, one weight of line,
// and at most two colours in each. Shapes that stand for a thing have a faint
// body of their own colour; those that stand for something to do are only lines.
//
// The grid has 16 units, that of the tool windows 20. Straight lines run
// through the middle of a pixel, at a half, so that they are sharp.

import type { ReactNode, SVGProps } from "react";

export interface IconProps extends Omit<SVGProps<SVGSVGElement>, "children"> {
  size?: number;
}

export interface Icon {
  (props: IconProps): ReactNode;
  /** The same drawing as text, for what is not made with React: the gutters of the editor. */
  markup(size?: number, className?: string): string;
}

/** The colours are CSS variables, so one drawing serves light and dark. */
type Tone = "blue" | "green" | "orange" | "red" | "purple" | "yellow" | "teal" | "pink" | "grey";

interface Shape {
  d: string;
  look: "line" | "soft" | "solid" | "dashed";
  tone?: Tone;
}

/** Only a line. */
const line = (d: string, tone?: Tone): Shape => ({ d, look: "line", tone });
/** A line around a faint body. */
const soft = (d: string, tone?: Tone): Shape => ({ d, look: "soft", tone });
/** A broken line around a faint body, for what is not complete by itself. */
const dashed = (d: string, tone?: Tone): Shape => ({ d, look: "dashed", tone });
/** Filled, with corners as round as the line. */
const solid = (d: string, tone?: Tone): Shape => ({ d, look: "solid", tone });

const ring = (x: number, y: number, r: number) => `M${x - r} ${y}a${r} ${r} 0 1 0 ${2 * r} 0a${r} ${r} 0 1 0 ${-2 * r} 0z`;
const box = (x: number, y: number, w: number, h: number, r: number) =>
  `M${x + r} ${y}h${w - 2 * r}a${r} ${r} 0 0 1 ${r} ${r}v${h - 2 * r}a${r} ${r} 0 0 1 ${-r} ${r}h${2 * r - w}a${r} ${r} 0 0 1 ${-r} ${-r}v${2 * r - h}a${r} ${r} 0 0 1 ${r} ${-r}z`;
const dot = (x: number, y: number, r = 0.35, tone?: Tone) => solid(ring(x, y, r), tone);

function draw(grid: number, shapes: Shape[], tone?: Tone): Icon {
  const look = `ic${grid === 20 ? " ic-tool" : ""}${tone ? ` ic-${tone}` : ""}`;
  const box = `0 0 ${grid} ${grid}`;
  const paths = shapes.map((s) => ({ d: s.d, className: `ic-${s.look}${s.tone ? ` ic-${s.tone}` : ""}` }));
  const Drawing = ({ size = grid, className = "", ...rest }: IconProps) => (
    <svg width={size} height={size} viewBox={box} className={`${look} ${className}`.trimEnd()} aria-hidden="true" {...rest}>
      {paths.map((path, i) => <path key={i} {...path} />)}
    </svg>
  );
  const markup = (size = grid, className = "") =>
    `<svg width="${size}" height="${size}" viewBox="${box}" class="${`${look} ${className}`.trimEnd()}" aria-hidden="true">${paths.map((path) => `<path d="${path.d}" class="${path.className}"/>`).join("")}</svg>`;
  return Object.assign(Drawing, { markup });
}

const icon = (...shapes: Shape[]) => draw(16, shapes);
const toned = (tone: Tone, ...shapes: Shape[]) => draw(16, shapes, tone);
const tool = (...shapes: Shape[]) => draw(20, shapes);

export const ActivityTool = tool(
  line("M2 10h4l2.5-6.5 3.2 13L14 10h4"),
  soft(ring(15.8, 4.2, 1.75)),
);

// ---- arrows and signs --------------------------------------------------------

export const ArrowUp = icon(line("M8 13V3.500M4 7.200l4-4 4 4"));
export const ArrowDown = icon(line("M8 3v9.500M4 8.800l4 4 4-4"));
export const ArrowLeft = icon(line("M13 8H3.500M7.200 4l-4 4 4 4"));
export const ArrowRight = icon(line("M3 8h9.500M8.800 4l4 4-4 4"));
export const ArrowUpRight = icon(line("m4.500 11.500 6.800-6.800M6 4.500h5.500V10"));
export const ArrowDownLeft = icon(line("m11.500 4.500-6.800 6.800M10 11.500H4.500V6"));
export const ArrowUpDown = icon(line("M5 12.800V3.500M2.600 5.800 5 3.400l2.400 2.400M11 3.200v9.300M8.600 10.200l2.400 2.400 2.400-2.400"));
export const ChevronUp = icon(line("m4 9.900 4-4 4 4"));
export const ChevronDown = icon(line("m4 6.100 4 4 4-4"));
export const ChevronLeft = icon(line("m9.900 4-4 4 4 4"));
export const ChevronRight = icon(line("m6.100 4 4 4-4 4"));
export const ChevronFirst = icon(line("M4.500 4v8M11.500 4l-4 4 4 4"));
export const ChevronLast = icon(line("M11.500 4v8M4.500 4l4 4-4 4"));
export const CollapseAll = icon(line("m4.500 2.700 3.500 3.500 3.500-3.500M4.500 13.300 8 9.800l3.500 3.500"));
export const ExpandAll = icon(line("M4.500 6.200 8 2.700l3.500 3.500M4.500 9.800 8 13.300l3.500-3.500"));
export const FoldLines = icon(line("M2.500 8h11M5.700 2.500 8 4.800l2.300-2.300M5.700 13.500 8 11.200l2.300 2.300"));
export const Plus = icon(line("M8 3.200v9.600M3.200 8h9.600"));
export const Minus = icon(line("M3.200 8h9.600"));
export const X = icon(line("m4.200 4.200 7.600 7.600M11.800 4.200l-7.600 7.600"));
export const Check = icon(line("m3.200 8.600 3.200 3.200 6.400-7"));
export const CheckAll = icon(line("m1.800 8.700 2.900 2.900 5.800-6.400M7.900 11.300l.3.300L14 5.200"));
export const Equal = icon(line("M3.500 6h9M3.500 10h9"));
export const More = icon(dot(3.500, 8, 0.55), dot(8, 8, 0.55), dot(12.500, 8, 0.55));
export const MoreVertical = icon(dot(8, 3.500, 0.55), dot(8, 8, 0.55), dot(8, 12.500, 0.55));
export const MenuBars = icon(line("M2.500 4.500h11M2.500 8h11M2.500 11.500h11"));
export const Grip = icon(dot(6, 4), dot(10, 4), dot(6, 8), dot(10, 8), dot(6, 12), dot(10, 12));

// ---- states ------------------------------------------------------------------

const disc = ring(8, 8, 5.800);
export const Circle = icon(line(disc));
export const CircleCheck = icon(soft(disc), line("m5.400 8.300 1.800 1.800 3.400-3.800"));
export const CircleX = icon(soft(disc), line("m6 6 4 4M10 6l-4 4"));
export const CircleMinus = icon(soft(disc), line("M5.500 8h5"));
export const CircleSlash = icon(soft(disc), line("m4.100 11.900 7.800-7.800"));
export const CircleDot = icon(soft(disc), dot(8, 8, 1.600));
export const CirclePause = icon(soft(disc), line("M6.500 6v4M9.500 6v4"));
export const CircleAlert = icon(soft(disc), line("M8 4.900v3.700"), dot(8, 11));
export const CircleHelp = icon(soft(disc), line("M6.300 6.400a1.750 1.750 0 1 1 2.500 1.550c-.5.250-.8.600-.8 1.150"), dot(8, 11.300));
export const Info = icon(soft(disc), line("M8 7.500v3.600"), dot(8, 5));
export const TriangleAlert = icon(soft("M8.900 2.700l5 8.900a1 1 0 0 1-.9 1.500H3a1 1 0 0 1-.9-1.500l5-8.900a1 1 0 0 1 1.800 0z"), line("M8 6v3"), dot(8, 11.100));
export const OctagonX = icon(soft("M5.700 2.500h4.600l3.200 3.200v4.600l-3.200 3.200H5.700l-3.200-3.200V5.700z"), line("m6.200 6.200 3.600 3.600M9.800 6.200l-3.600 3.600"));
export const Spinner = icon(line("M8 2.500A5.500 5.500 0 1 1 2.500 8"));
export const Lock = icon(soft(box(3.500, 7, 9, 6.500, 1.400)), line("M5.500 7V5a2.500 2.500 0 0 1 5 0v2"));
export const Unlock = icon(soft(box(3.500, 7, 9, 6.500, 1.400)), line("M5.500 7V5a2.500 2.500 0 0 1 4.800-.9"));
export const Star = icon(soft("m8 2.300 1.750 3.600 3.950.550-2.850 2.800.680 3.950L8 11.300l-3.530 1.900.680-3.950L2.300 6.450l3.950-.550z"));
export const Pin = icon(soft("M6 2.500h4l-.4 4.200 1.900 1.900v1.100h-7V8.600l1.900-1.900z"), line("M8 9.800v3.900"));
export const PinOff = icon(line("M6.100 3.500 6 2.500h4l-.4 4.200 1.900 1.900v.500M9.300 9.700H4.500V8.600l1.900-1.900M8 9.800v3.900M2.500 2.500l11 11"));
export const Eye = icon(soft("M1.700 8c1.500-2.900 3.700-4.400 6.300-4.400S12.800 5.100 14.300 8c-1.500 2.900-3.700 4.400-6.300 4.400S3.200 10.900 1.700 8z"), line(ring(8, 8, 1.900)));
export const EyeOff = icon(line("M6.400 3.800c.5-.1 1-.2 1.600-.2 2.600 0 4.800 1.500 6.300 4.400-.4.800-.900 1.500-1.400 2.100M10.300 11.800c-.700.400-1.500.600-2.300.600-2.600 0-4.800-1.500-6.300-4.400.700-1.300 1.500-2.300 2.500-3.100M2.500 2.500l11 11"));
export const Bell = icon(soft("M4.200 6.900a3.800 3.800 0 0 1 7.600 0c0 2.700.8 3.500 1.500 4.300H2.700c.7-.8 1.500-1.600 1.500-4.300z"), line("M6.700 13.400a1.400 1.400 0 0 0 2.600 0"));

// ---- running and debugging ---------------------------------------------------

const triangle = "M5.200 3.500v9a.5.500 0 0 0 .770.420l7-4.500a.5.500 0 0 0 0-.840l-7-4.500a.5.500 0 0 0-.770.420z";
const bug = [
  soft("M8 5.700c2 0 3.200 1.400 3.200 3.500v.8c0 2.200-1.300 3.600-3.200 3.600S4.800 12.200 4.800 10v-.800c0-2.100 1.200-3.500 3.200-3.500z"),
  line("M5.900 6.200v-.9a2.100 2.100 0 0 1 4.200 0v.9M4.800 9.500H2.300M13.700 9.500h-2.500M5.100 11.700l-2 1.600M10.900 11.700l2 1.600M5.300 7.300 3.300 5.500M10.700 7.300l2-1.800M8 8.500v5"),
];
export const Play = icon(solid(triangle));
export const PlayAll = icon(solid("M2.700 4v8a.4.400 0 0 0 .630.330L8.200 8.700V12a.4.400 0 0 0 .630.330l5.200-4a.4.400 0 0 0 0-.660l-5.200-4A.4.400 0 0 0 8.200 4v3.300L3.330 3.670A.4.400 0 0 0 2.700 4z"));
export const Bug = icon(...bug);
export const Stop = icon(solid(box(4, 4, 8, 8, 1.200)));
export const Pause = icon(solid(box(4, 3.500, 2.500, 9, 0.700)), solid(box(9.500, 3.500, 2.500, 9, 0.700)));
export const Resume = icon(line("M3.500 3.500v9"), solid("M6.500 3.800v8.400a.4.400 0 0 0 .620.340l6.300-4.200a.4.400 0 0 0 0-.680l-6.300-4.200a.4.400 0 0 0-.620.340z"));
export const Rerun = icon(line("M13.200 8a5.200 5.200 0 1 1-1.700-3.850L13.200 5.700M13.200 2.600v3.100h-3.100"));
export const RerunFailed = icon(line("M13.200 8a5.200 5.200 0 1 1-1.700-3.850L13.200 5.700M13.200 2.600v3.100h-3.100"), line("M8 5.700v2.600", "red"), dot(8, 10.400, 0.350, "red"));
export const StepOver = icon(line("M2.800 8.300a5.300 5.300 0 0 1 10-1.700M13.200 3.300v3.500H9.700"), dot(8, 11.700, 1));
export const StepInto = icon(line("M8 2.500v6M5 5.800l3 3 3-3"), dot(8, 12.500, 1));
export const ForceInto = icon(line("M8 2.500v6M5 5.800l3 3 3-3", "red"), dot(8, 12.500, 1));
export const StepOut = icon(line("M8 8.800v-6M5 5.500l3-3 3 3"), dot(8, 12.500, 1));
export const RunToCursor = icon(line("M2.500 8h5.800M5.800 5.300 8.500 8l-2.700 2.700M10.300 3c.700 0 1.400.2 1.700.8.300-.600 1-.8 1.700-.8M12 3.800v8.400M10.300 13c.700 0 1.400-.200 1.700-.800.300.600 1 .800 1.700.800"));
export const DropFrame = icon(line("M3 6.500h6.700a3.300 3.300 0 0 1 0 6.600H6M5.800 3.700 3 6.500l2.800 2.800"));
export const HotSwap = toned("orange", soft("M8 14c2.700 0 4.500-1.800 4.500-4.200 0-2.900-2.300-3.900-2.800-7.300-2 1-2.900 2.700-2.700 4.500-.700-.300-1.100-.900-1.300-1.600C4.500 6.500 3.500 8 3.500 9.800 3.500 12.200 5.300 14 8 14z"));
export const Bolt = icon(soft("M8.900 2 3.700 8.900h3.900L7.100 14l5.200-6.900H8.400z"));
export const BreakpointList = icon(dot(4, 4.500, 1.300, "red"), dot(4, 11.500, 1.300, "red"), line("M8 4.500h5.500M8 11.500h5.500"));
export const MuteBreakpoints = icon(soft(ring(8, 8, 4.300)), line("m2.800 13.200 10.400-10.400"));
export const Watch = icon(soft(ring(4.600, 9.500, 2.400)), soft(ring(11.400, 9.500, 2.400)), line("M7 9.200c.6-.500 1.400-.500 2 0M2.200 9.300l1.300-5M13.800 9.300l-1.300-5"));
export const Hammer = icon(soft("m6.300 5.300 2.600-2.600c.300-.3.700-.3 1-.1l3.500 2.500c.4.300.4.800.1 1.100L12 7.800c-.300.300-.700.300-1 0l-.9-.9z"), line("M8.200 5.900 2.900 11.200a1.100 1.100 0 0 0 1.600 1.600l5.300-5.300"));
export const Coverage = icon(soft("M8 2.200 13 4v4c0 3-2 5-5 6-3-1-5-3-5-6V4z"), line("m5.800 8 1.600 1.600 2.900-3.200"));

// ---- doing things --------------------------------------------------------------

export const Search = icon(line(`${ring(7.100, 7.100, 4.400)}M10.400 10.400l3.200 3.200`));
export const Replace = icon(line(`${ring(6, 6, 3.500)}M8.600 8.600l1.600 1.600M13.500 9v1.500a2 2 0 0 1-2 2H6.500M8.500 10.500l-2 2 2 2`));
export const Gear = icon(
  soft("M6.900 2.300h2.200l.350 1.650 1.100.630 1.600-.520 1.100 1.880-1.250 1.130v1.260l1.250 1.130-1.100 1.880-1.600-.520-1.100.630-.350 1.650H6.900l-.350-1.650-1.100-.630-1.600.520-1.100-1.880L4 8.330V7.070L2.750 5.940l1.100-1.880 1.600.520 1.100-.630z"),
  line(ring(8, 7.700, 1.800)),
);
export const Refresh = icon(line("M13.200 6.300A5.400 5.400 0 0 0 3.600 5L2.500 6.300M2.500 3.200v3.100h3.100M2.800 9.700a5.400 5.400 0 0 0 9.600 1.300l1.100-1.300M13.500 12.800V9.700h-3.100"));
export const RotateCcw = icon(line("M2.800 8a5.200 5.200 0 1 0 1.700-3.850L2.800 5.700M2.800 2.600v3.100h3.100"));
export const Undo = icon(line("M3 6.500h6.700a3.300 3.300 0 0 1 0 6.600H6M5.800 3.700 3 6.500l2.800 2.800"));
export const Redo = icon(line("M13 6.500H6.300a3.300 3.300 0 0 0 0 6.600H10M10.200 3.700 13 6.500l-2.800 2.800"));
export const Locate = icon(line(`${ring(8, 8, 4)}M8 1.800V4M8 12v2.200M1.800 8H4M12 8h2.200`), dot(8, 8, 0.900));
export const Filter = icon(soft("M2.500 3.500h11L9.300 8.300v3.900l-2.600 1.300V8.300z"));
export const Sort = icon(line("M4.500 3.200v9.300M2.300 10.300l2.200 2.200 2.200-2.200M9 4.500h4.500M9 8h3.500M9 11.500h2"));
export const Copy = icon(soft(box(5.500, 5.500, 8, 8, 1.500)), line("M3.700 10.500h-.2a1 1 0 0 1-1-1v-6a1 1 0 0 1 1-1h6a1 1 0 0 1 1 1v.2"));
export const Pencil = icon(soft("m2.800 13.200.600-3 7.100-7.100a1.200 1.200 0 0 1 1.700 0l.7.700a1.200 1.200 0 0 1 0 1.700l-7.100 7.100z"), line("m9.300 4.300 2.400 2.400"));
export const EditFile = icon(line("M7.500 3H4a1.500 1.500 0 0 0-1.500 1.500V12A1.500 1.500 0 0 0 4 13.500h7.500A1.500 1.500 0 0 0 13 12V8.500"), soft("m6.200 9.800.4-1.900 5.200-5.200a.9.900 0 0 1 1.300 0l.2.200a.9.900 0 0 1 0 1.300L8.100 9.400z"));
export const Trash = icon(line("M2.700 4.500h10.600M6 4.300V3.200a.8.800 0 0 1 .8-.8h2.400a.8.800 0 0 1 .8.800v1.100M6.600 7.300v3.600M9.400 7.300v3.600"), soft("m3.900 4.600.6 7.800a1.200 1.200 0 0 0 1.200 1.100h4.600a1.200 1.200 0 0 0 1.200-1.100l.6-7.800z"));
export const Eraser = icon(soft("M6 13 2.900 9.900a1.200 1.200 0 0 1 0-1.700L8 3.100a1.200 1.200 0 0 1 1.700 0l3.200 3.200a1.200 1.200 0 0 1 0 1.700l-5 5z"), line("M5.300 5.800l4.900 4.900M6 13h7.500"));
export const Download = icon(line("M8 2.500v7.300M5 7l3 3 3-3M2.800 10.800V12a1.400 1.400 0 0 0 1.400 1.400h7.600a1.400 1.400 0 0 0 1.400-1.400v-1.200"));
export const Upload = icon(line("M8 10V2.700M5 5.500l3-3 3 3M2.800 10.800V12a1.400 1.400 0 0 0 1.400 1.400h7.600a1.400 1.400 0 0 0 1.400-1.400v-1.200"));
export const Import = icon(line("M13.500 8H6.200M9 5 6 8l3 3M6.500 2.500H4A1.500 1.500 0 0 0 2.500 4v8A1.500 1.500 0 0 0 4 13.500h2.500"));
export const ExternalLink = icon(line("M9 2.500h4.500V7M13.300 2.700 7.800 8.200M11.500 9.500V12a1.500 1.500 0 0 1-1.500 1.500H4A1.500 1.500 0 0 1 2.500 12V6A1.500 1.500 0 0 1 4 4.500h2.500"));
export const Send = icon(soft("m2.600 7.300 10.700-4.700-4.700 10.700-1.700-4.200z"), line("M6.900 9.100 13 2.900"));
export const Link = icon(line("M7 5.200 8.700 3.500a2.700 2.700 0 0 1 3.800 3.800L10.800 9M9 10.800l-1.700 1.700a2.700 2.700 0 0 1-3.800-3.800L5.200 7M6.300 9.700l3.400-3.400"));
export const Plug = icon(line("M5.500 2.300v3.200M10.500 2.300v3.200M8 11.700v2.300"), soft("M3.700 5.500h8.600v1.900a4.300 4.300 0 0 1-8.600 0z"));
export const Sparkles = icon(soft("M6.700 3.200c.5 2.700 1.400 3.600 4.100 4.100-2.700.5-3.600 1.400-4.100 4.100-.500-2.700-1.400-3.600-4.100-4.100 2.700-.5 3.600-1.400 4.100-4.100z"), line("M12 10v3.400M10.300 11.700h3.400M12.200 2.500v2"));
export const Bulb = icon(soft("M5.900 10.100a4.100 4.100 0 1 1 4.200 0c-.400.300-.600.700-.600 1.100v.3h-3v-.300c0-.400-.2-.8-.6-1.100z"), line("M6.700 13.600h2.600"));
export const Reformat = icon(line("M2.500 3.500h11M6.500 6.500h7M6.500 9.500h7M2.500 12.500h11M2.500 6.300 4.300 8 2.500 9.700"));
export const Maximize = icon(line("M2.500 6V4A1.500 1.500 0 0 1 4 2.500h2M10 2.500h2A1.500 1.500 0 0 1 13.500 4v2M13.500 10v2a1.500 1.500 0 0 1-1.500 1.500h-2M6 13.500H4A1.500 1.500 0 0 1 2.500 12v-2"));
export const SplitRight = icon(line(`${box(2.500, 3, 11, 10, 1.500)}M8 3v10`), soft("M8 3h4a1.500 1.500 0 0 1 1.500 1.500v7A1.500 1.500 0 0 1 12 13H8z"));
export const SplitDown = icon(line(`${box(2.500, 3, 11, 10, 1.500)}M2.500 8h11`), soft("M2.500 8h11v3.500A1.500 1.500 0 0 1 12 13H4a1.500 1.500 0 0 1-1.500-1.500z"));
export const PanelRight = icon(line(box(2.500, 3, 11, 10, 1.500)), soft("M9.500 3H12a1.500 1.500 0 0 1 1.500 1.500v7A1.500 1.500 0 0 1 12 13H9.500z"));
export const PanelBottom = icon(line(box(2.500, 3, 11, 10, 1.500)), soft("M2.500 9.500h11v2A1.500 1.500 0 0 1 12 13H4a1.500 1.500 0 0 1-1.500-1.500z"));
export const PanelBottomOff = icon(line(`${box(2.500, 3, 11, 10, 1.500)}M2.500 9.500h11`));
export const MatchCase = icon(line(`M1.800 12 4.900 4l3.100 8M2.900 9.300h4M14 7.200V12M14 9.600a2.200 2.400 0 1 1-4.400 0 2.200 2.400 0 1 1 4.400 0z`));
export const WholeWord = icon(line("M2.500 10.500v1a1 1 0 0 0 1 1h9a1 1 0 0 0 1-1v-1M4 4l1.700 5.300L8 4.500l2.300 4.800L12 4"));
export const Regex = icon(line("M10 2.800v6M7.400 4.300 12.600 7.300M12.600 4.300 7.400 7.300"), dot(4.200, 11.800, 0.800));
export const Command = icon(line("M6 6V4.300A1.800 1.800 0 1 0 4.300 6zM10 6h1.700A1.800 1.800 0 1 0 10 4.300zM10 10v1.700a1.800 1.800 0 1 0 1.700-1.700zM6 10H4.300A1.800 1.800 0 1 0 6 11.700zM6 6h4v4H6z"));
export const Keyboard = icon(soft(box(1.500, 4, 13, 8, 1.500)), line("M5 9.700h6"), dot(4.200, 6.700), dot(6.700, 6.700), dot(9.300, 6.700), dot(11.800, 6.700));
export const TextSize = icon(line("M2.500 5V3.500h7V5M6 3.500v9M4.500 12.500h3M9.500 8.500V7.500h4.500v1M11.750 7.500v5M10.800 12.500h1.900"));
export const Palette = icon(soft("M8 2.300c-3.300 0-5.800 2.400-5.800 5.600 0 3.300 2.500 5.800 5.700 5.800 1 0 1.500-.6 1.500-1.300 0-.900-.9-1.200-.9-2 0-.700.6-1.200 1.400-1.200h1.500c1.500 0 2.400-1 2.400-2.400 0-2.600-2.500-4.500-5.800-4.500z"), dot(5, 7, 0.400), dot(7, 4.900, 0.400), dot(10, 5.200, 0.400));
export const Translate = icon(line("M2 4h6.500M5.200 2.500V4M3 4c.5 2.200 2 4 4.300 5M7.400 4c-.5 2.400-2.200 4.300-4.900 5.300M8.500 13.500 11.300 7l2.700 6.500M9.500 11.300h3.600"));
export const Sun = icon(soft(ring(8, 8, 2.700)), line("M8 1.800v1.400M8 12.800v1.400M1.800 8h1.400M12.800 8h1.400M3.600 3.600l1 1M11.400 11.400l1 1M12.400 3.600l-1 1M4.600 11.400l-1 1"));
export const Moon = icon(soft("M13.300 9.700A5.800 5.800 0 0 1 6.300 2.700a5.800 5.800 0 1 0 7 7z"));
export const Clock = icon(soft(disc), line("M8 4.700V8l2.300 1.500"));
export const History = icon(line("M2.800 8a5.200 5.200 0 1 0 1.700-3.850L2.800 5.700M2.800 2.600v3.100h3.100M8 5.300V8l1.900 1.300"));
export const Maven = toned("blue", line("M2.500 12V4.700M2.500 7.300c.4-1.700 1.400-2.600 2.800-2.600 1.500 0 2.400.900 2.400 2.500V12M7.700 7.300c.4-1.700 1.500-2.600 2.900-2.600 1.600 0 2.600.900 2.600 2.500V12"));
export const Gradle = toned("teal", soft("M13 5.300A5.700 5.700 0 1 0 13.700 8.700H9.200v1.800"));
export const Puzzle = icon(soft("M6.200 4.200v-.600a1.500 1.500 0 1 1 3 0v.600h2.300a1 1 0 0 1 1 1v2.300h-.600a1.500 1.500 0 1 0 0 3h.600v2a1 1 0 0 1-1 1h-8a1 1 0 0 1-1-1V5.200a1 1 0 0 1 1-1z"));
export const ClearAll = Trash;

// ---- version control -----------------------------------------------------------

export const Branch = icon(line(`${ring(4.500, 3.800, 1.600)}${ring(4.500, 12.200, 1.600)}${ring(11.500, 5.500, 1.600)}M4.500 5.400v5.200M11.500 7.100c0 2.200-2.200 2.400-4 2.600-1.700.2-3 .5-3 .9`));
export const BranchPlus = icon(line(`${ring(4.500, 3.800, 1.600)}${ring(4.500, 12.200, 1.600)}M4.500 5.400v5.200M11.500 2.800v5M9 5.300h5M11.500 9.800c0 .8-1.500 1-3.500 1.100`));
export const Commit = icon(soft(ring(8, 8, 2.900)), line("M1.800 8h3.300M10.900 8h3.300"));
export const Merge = icon(line(`${ring(4.500, 3.800, 1.600)}${ring(4.500, 12.200, 1.600)}${ring(11.500, 9, 1.600)}M4.500 5.400v5.200M4.600 5.500c.4 2.300 2.200 3.400 5.300 3.500`));
export const Tag = icon(soft("M2.500 3.500a1 1 0 0 1 1-1h4.300c.3 0 .5.100.700.300l4.800 4.800a1 1 0 0 1 0 1.400l-4.300 4.300a1 1 0 0 1-1.400 0L2.800 8.500a1 1 0 0 1-.3-.7z"), dot(5.400, 5.400, 0.450));
export const Shelf = icon(soft("M3.500 6.500h9v5.300a1.200 1.200 0 0 1-1.200 1.200H4.700a1.200 1.200 0 0 1-1.200-1.200z"), line("M2.500 3.500h11v3h-11zM6.500 9h3"));
export const Unshelve = icon(soft("M3.500 6.500h9v5.300a1.200 1.200 0 0 1-1.200 1.200H4.700a1.200 1.200 0 0 1-1.200-1.200z"), line("M2.500 6.500v-3h3M13.500 6.500v-3h-3M8 10.500V2.800M6 4.700l2-2 2 2"));
export const Cloud = icon(soft("M4.700 12A3 3 0 0 1 4.400 6a4 4 0 0 1 7.700.9 2.600 2.600 0 0 1-.5 5.100z"));
export const Fetch = icon(line("M5 9.900A2.700 2.700 0 0 1 4.500 4.600a4 4 0 0 1 7.500.9 2.400 2.400 0 0 1 .4 4.300M8 7.200v6M5.700 11 8 13.300l2.300-2.300"));
export const DiffFile = icon(soft("M4.500 1.900h4.600l3.400 3.400v7.300a1.500 1.500 0 0 1-1.500 1.500H4.500A1.500 1.500 0 0 1 3 12.600V3.400a1.500 1.500 0 0 1 1.500-1.500z"), line("M7.700 5v3.400M6 6.700h3.400M6 11h3.400"));
export const Conflict = toned("red", line("M3 3.500h3.200L8 8l1.800-4.500H13M8 8v5M6 11.200 8 13l2-1.800"));

// ---- things ----------------------------------------------------------------------

const page = "M4.500 1.900h4.600l3.400 3.400v7.300a1.500 1.500 0 0 1-1.500 1.500H4.500A1.500 1.500 0 0 1 3 12.600V3.400a1.500 1.500 0 0 1 1.500-1.500z";
const corner = "M8.900 2v2.500a1 1 0 0 0 1 1h2.500";
export const Page = icon(soft(page), line(corner));
export const CodePage = icon(soft(page), line("M6.600 7.200 5 9l1.600 1.800M9 7.200 10.600 9 9 10.800"));
export const PageSearch = icon(line("M12.500 6.500V5.300L9.100 1.900H4.500A1.500 1.500 0 0 0 3 3.400v9.200a1.500 1.500 0 0 0 1.500 1.500H6M8.900 2v2.500a1 1 0 0 0 1 1h2.500"), soft(ring(9.800, 10.300, 2.400)), line("m11.600 12.100 1.900 1.900"));
export const Console = toned("blue", soft(box(2, 3, 12, 10, 1.600)), line("m4.700 6.200 2 1.900-2 1.900M8.200 10.200h3"));
export const Log = icon(soft(page), line(`${corner}M5.500 8h4.800M5.500 10.700h3`));
export const Box = icon(soft("M8 1.900 13.500 4.800v6.400L8 14.100 2.500 11.200V4.800z"), line("M2.700 4.900 8 7.700l5.300-2.800M8 7.700v6.200"));
export const BoxPlus = icon(line("M13.500 7V4.800L8 1.900 2.500 4.800v6.400L8 14.100M2.700 4.900 8 7.700l5.300-2.800M8 7.700v6.200M12 9.500v4.500M9.750 11.750h4.500"));
export const Books = icon(soft(box(2.500, 2.800, 3, 10.400, 0.700)), soft(box(5.500, 2.800, 3, 10.400, 0.700)), soft("m9.700 3.900 2.300-.6a.6.600 0 0 1 .730.430l2.200 8.200a.6.600 0 0 1-.430.730l-1.700.460a.6.600 0 0 1-.730-.430z"));
export const Server = icon(soft(box(2.500, 2.800, 11, 4.600, 1.200)), soft(box(2.500, 8.600, 11, 4.600, 1.200)), dot(5, 5.100), dot(5, 10.900), line("M8 5.100h3M8 10.900h3"));
export const Globe = icon(soft(disc), line("M2.300 8h11.400M8 2.200c1.700 1.600 2.600 3.600 2.600 5.800S9.700 12.200 8 13.800C6.300 12.200 5.400 10.200 5.400 8S6.300 3.800 8 2.200z"));
export const Key = icon(soft(ring(5.200, 10.800, 2.700)), line("m7.200 8.800 5.900-5.900M10.700 5.300l1.900 1.900M9 7l1.300 1.300"));
export const Database = icon(soft("M2.800 4.200c0-1.200 2.300-2.100 5.200-2.100s5.200.900 5.200 2.100v7.600c0 1.200-2.300 2.100-5.200 2.100s-5.200-.900-5.200-2.100z"), line("M2.800 4.200c0 1.200 2.300 2.100 5.200 2.100s5.200-.900 5.200-2.100M2.800 8c0 1.200 2.300 2.100 5.200 2.100s5.200-.900 5.200-2.100"));
const table = [soft(box(2.500, 2.800, 11, 10.400, 1.400)), line("M2.500 6.300h11M6.300 6.300v6.900M2.500 9.700h11")];
const view = [soft(box(2.500, 2.800, 11, 10.400, 1.400)), line("M2.500 6.300h11M5 9h6M5 11h3.500")];
const column = [line(`${box(2.500, 2.800, 11, 10.400, 1.400)}M6.200 2.800v10.400M9.800 2.800v10.400`), solid("M6.200 2.800h3.600v10.400H6.200z")];
const layers = [soft("M8 2.300 13.800 5.300 8 8.300 2.200 5.300z"), line("M2.400 8.100 8 11l5.600-2.900M2.400 10.800 8 13.700l5.600-2.900")];
export const Table = icon(...table);
export const View = icon(...view);
export const Column = icon(...column);
export const Layers = icon(...layers);
export const TableNode = toned("blue", ...table);
export const ViewNode = toned("purple", ...view);
export const ColumnNode = toned("teal", ...column);
export const SchemaNode = toned("orange", ...layers);
export const Columns = icon(soft(box(2.500, 2.800, 11, 10.400, 1.400)), line("M6.200 2.800v10.400M9.800 2.800v10.400"));
export const Graph = icon(soft(box(5.700, 2, 4.600, 3.600, 1)), soft(box(1.800, 10.400, 4.600, 3.600, 1)), soft(box(9.600, 10.400, 4.600, 3.600, 1)), line("M8 5.600V8M4.100 10.400V9a1 1 0 0 1 1-1h5.800a1 1 0 0 1 1 1v1.400"));
export const Plan = icon(soft(ring(3.800, 8, 1.700)), soft(ring(12, 3.900, 1.700)), soft(ring(12, 12.100, 1.700)), line("M5.500 8h1.500c1.800 0 1.500-4.100 3.300-4.100M7 8c1.800 0 1.500 4.100 3.300 4.100"));
export const Coffee = icon(soft("M2.800 5.800h8v3.700a3 3 0 0 1-3 3h-2a3 3 0 0 1-3-3z"), line("M10.800 6.500h.900a1.700 1.700 0 0 1 0 3.400h-.9M5.200 1.900v1.700M8.400 1.900v1.700M2.500 14.200h8.600"));
export const Leaf = toned("green", soft("M13.200 2.800c.600 5.300-1.300 9.700-6 9.700-2.600 0-4.200-1.800-4.200-4 0-4.400 5.400-3.600 10.200-5.700z"), line("M2.800 13.500c1.300-2.900 3.200-4.900 6-6"));
export const Flask = toned("teal", soft("M6.500 2.500v3.900l-3.200 5.500a1.100 1.100 0 0 0 1 1.600h7.400a1.100 1.100 0 0 0 1-1.600L9.500 6.400V2.500"), line("M5.700 2.500h4.600M5 9.800h6"));
export const Window = icon(soft(box(2, 3, 12, 10, 1.600)), line("M2 6h12"), dot(4.200, 4.500, 0.200), dot(6, 4.500, 0.200));
export const Remote = icon(soft(box(2, 8.500, 6, 5, 1.200)), soft(box(8, 2.500, 6, 5, 1.200)), line("M5 8.500V6.300A1.300 1.300 0 0 1 6.300 5H8M11 7.500v2.200A1.300 1.300 0 0 1 9.700 11H8"));
export const Tomcat = toned("yellow", soft("M3 6.500 2.700 2.600 5.600 4.500a7 7 0 0 1 4.800 0l2.900-1.900L13 6.500c.6 1 .9 2 .9 2.900 0 2.500-2.500 4.200-5.900 4.200S2.100 11.900 2.100 9.400c0-.9.3-1.900.9-2.900z"), dot(5.700, 8.500, 0.400), dot(10.300, 8.500, 0.400), line("m7.300 10.600.7.600.7-.6"));
export const TestTree = icon(soft(box(2.500, 2.500, 4, 3.500, 0.900)), soft(box(9.500, 6.250, 4, 3.500, 0.900)), soft(box(9.500, 10.800, 4, 3, 0.900)), line("M4.500 6v6.300h5M4.500 8h5"));
export const Boxes = icon(soft(box(2.500, 8.500, 5, 5, 1)), soft(box(8.500, 8.500, 5, 5, 1)), soft(box(5.500, 2.500, 5, 5, 1)));
export const Bookmark = icon(soft("M4.500 2.500h7a1 1 0 0 1 1 1v10.300L8 10.700l-4.500 3.100V3.500a1 1 0 0 1 1-1z"));
export const Todo = icon(line("m2.300 4.200 1.200 1.200 2.200-2.400M2.300 10.700l1.200 1.200 2.200-2.400M8.500 4.500h5M8.500 11h5"));
export const Shapes = icon(soft("M8 2 10.600 6.500H5.400z"), soft(box(2.500, 9, 4.500, 4.500, 0.800)), soft(ring(11.250, 11.250, 2.300)));

// ---- folders ---------------------------------------------------------------------

const folder = "M2 4.500A1.500 1.500 0 0 1 3.500 3h2.600c.400 0 .800.200 1.100.500l.9 1c.2.200.5.400.9.400h3.500A1.500 1.500 0 0 1 14 6.400v5.100a1.500 1.500 0 0 1-1.500 1.500h-9A1.500 1.500 0 0 1 2 11.500z";
/** The folder with a place left free for a mark at its foot. */
const marked = "M8.300 13H3.500A1.500 1.500 0 0 1 2 11.500v-7A1.500 1.500 0 0 1 3.500 3h2.600c.400 0 .800.200 1.100.500l.9 1c.2.200.5.400.9.400h3.500A1.500 1.500 0 0 1 14 6.400v1.900";
export const Folder = toned("grey", soft(folder));
export const FolderOpened = toned("grey", soft("M2 11.500v-7A1.500 1.500 0 0 1 3.500 3h2.600c.400 0 .800.200 1.100.500l.9 1c.2.200.5.400.9.400h2.700a1.500 1.500 0 0 1 1.500 1.500v.900"), soft("M3.700 8.100a1.200 1.200 0 0 1 1.100-.8h8.600a.9.900 0 0 1 .850 1.200l-1.350 3.700a1.200 1.200 0 0 1-1.100.8H3.100A1.100 1.100 0 0 1 2 11.900z"));
export const FolderSources = toned("blue", soft(folder));
export const FolderTests = toned("green", soft(folder));
export const FolderResources = draw(16, [soft(marked, "grey"), line("M10.200 10.300h4M10.200 12h4M10.200 13.700h4", "purple")]);
export const FolderTestResources = draw(16, [soft(marked, "grey"), line("M10.200 10.300h4M10.200 12h4M10.200 13.700h4", "green")]);
export const FolderModule = draw(16, [soft(marked, "grey"), solid(box(10.500, 10.300, 3.400, 3.400, 0.500), "blue")]);
export const FolderExcluded = toned("orange", soft(folder));
export const FolderPackage = draw(16, [soft(folder, "grey"), dot(8, 9, 1, "grey")]);
export const OpenFolder = icon(soft("M2 11.500v-7A1.500 1.500 0 0 1 3.500 3h2.600c.400 0 .800.200 1.100.500l.9 1c.2.200.5.400.9.400h2.700a1.500 1.500 0 0 1 1.500 1.500v.900"), soft("M3.700 8.100a1.200 1.200 0 0 1 1.100-.8h8.600a.9.900 0 0 1 .850 1.200l-1.350 3.700a1.200 1.200 0 0 1-1.100.8H3.100A1.100 1.100 0 0 1 2 11.900z"));
export const FolderUp = icon(line(marked), line("M11.500 14.200V10M9.700 11.800l1.800-1.800 1.800 1.800"));
export const FolderPlus = icon(line(marked), line("M11.500 9.700v4.600M9.200 12h4.600"));
export const FolderTree = icon(line("M3.500 2.500v8.300a1 1 0 0 0 1 1h3M3.500 5h4"), soft(box(7.500, 3.200, 6, 3.600, 0.900)), soft(box(7.500, 10, 6, 3.600, 0.900)));

// ---- kinds of files --------------------------------------------------------------

export const TextFile = toned("grey", line("M3 4.500h10M3 8h10M3 11.500h6"));
export const XmlFile = toned("orange", line("M4.800 4.700 1.700 8l3.100 3.300M11.200 4.700 14.300 8l-3.100 3.300M9.200 3.200 6.800 12.800"));
export const HtmlFile = toned("orange", soft("m2.800 2.500.9 9.700L8 13.700l4.300-1.500.9-9.700z"), line("M10.700 5H5.400l.25 2.700h4.700L10 10.600l-2 .7-2-.7-.1-.9"));
export const MapperFile = draw(16, [line("M4.300 3.200 1.700 6l2.600 2.800M8.700 3.200 11.300 6l-.9 1", "orange"), soft("M7.700 9.700c0-.7 1.400-1.300 3.200-1.300s3.200.6 3.200 1.300v3.300c0 .7-1.400 1.300-3.200 1.300s-3.200-.600-3.200-1.300z", "blue"), line("M7.700 9.700c0 .7 1.400 1.300 3.200 1.300s3.200-.600 3.200-1.300", "blue")]);
export const YamlFile = toned("purple", dot(2.700, 4, 0.450), dot(5.200, 8, 0.450), dot(5.200, 12, 0.450), line("M5.500 4h8M8 8h5.500M8 12h3.500"));
export const ConfigFile = toned("purple", line(`M2.500 5h4.700M11.300 5h2.200M2.500 11h2.200M8.800 11h4.700`), soft(ring(9.200, 5, 2)), soft(ring(6.700, 11, 2)));
export const SpringFile = Leaf;
export const JsonFile = toned("yellow", line("M6 2.800c-1.500 0-2 .700-2 1.900v1.600C4 7.300 3.500 8 2.500 8 3.500 8 4 8.700 4 9.700v1.600c0 1.200.5 1.900 2 1.900M10 2.800c1.500 0 2 .700 2 1.900v1.600c0 1 .5 1.700 1.500 1.700-1 0-1.500.700-1.500 1.700v1.600c0 1.200-.5 1.900-2 1.900"));
export const SqlFile = draw(16, [soft("M2.800 4.200c0-1.200 2.300-2.100 5.200-2.100s5.200.900 5.200 2.100v7.600c0 1.200-2.300 2.100-5.200 2.100s-5.200-.900-5.200-2.100z"), line("M2.800 4.200c0 1.200 2.300 2.100 5.200 2.100s5.200-.900 5.200-2.100M2.800 8c0 1.200 2.300 2.100 5.200 2.100s5.200-.900 5.200-2.100")], "blue");
export const MarkdownFile = toned("blue", line("M1.800 11.200V4.800l3 3.500 3-3.500v6.400M12 4.800v6M9.800 8.700l2.200 2.300 2.200-2.300"));
export const JsFile = toned("yellow", soft(box(2, 2, 12, 12, 1.800)), line("M6.800 6.700v3.500a1.200 1.200 0 0 1-2.400.200M11.600 7.600c-.200-.6-.700-1-1.400-1s-1.300.4-1.300 1c0 1.500 2.800.7 2.800 2.300 0 .7-.6 1.200-1.400 1.200s-1.400-.4-1.600-1.100"));
export const TsFile = toned("blue", soft(box(2, 2, 12, 12, 1.800)), line("M4 6.700h3.400M5.700 6.700v4.400M11.600 7.600c-.200-.6-.700-1-1.400-1s-1.300.4-1.300 1c0 1.500 2.800.7 2.800 2.300 0 .7-.6 1.200-1.400 1.200s-1.400-.4-1.600-1.100"));
export const VueFile = toned("green", soft("M1.700 3h3L8 8.500 11.300 3h3L8 13.700z"), line("M5.800 3 8 6.700 10.200 3"));
export const CssFile = toned("blue", line("M6.300 2.800 4.800 13.200M11.200 2.800 9.700 13.200M3 6h10.500M2.500 10H13"));
export const ScssFile = toned("pink", line("M6.300 2.800 4.800 13.200M11.200 2.800 9.700 13.200M3 6h10.500M2.500 10H13"));
export const ShellFile = toned("green", soft(box(2, 3, 12, 10, 1.600)), line("m4.700 6.200 2 1.900-2 1.900M8.200 10.200h3"));
export const ImageFile = toned("teal", soft(box(2, 3, 12, 10, 1.600)), line("m2.500 11.300 3.200-3.200 2.500 2.400 1.800-1.700 3.500 3.200"), dot(10.800, 5.800, 0.600));
export const ArchiveFile = toned("orange", soft(page), line("M7 2v1.200M8.200 4v1.200M7 6v1.200M8.200 8v1.200"), soft(box(6.500, 10, 2.200, 2.200, 0.500)));
export const CsvFile = toned("green", soft(box(2.500, 2.800, 11, 10.400, 1.400)), line("M2.500 6.300h11M6.300 6.300v6.900M2.500 9.700h11"));
export const KotlinFile = toned("purple", soft("M2.800 2.500h10.400L7.900 8l5.300 5.500H2.800z"));
export const GroovyFile = toned("blue", soft("m8 2.300 1.750 3.600 3.950.550-2.850 2.800.680 3.950L8 11.300l-3.530 1.900.680-3.950L2.300 6.450l3.950-.550z"));
export const GitFile = toned("red", soft("M7.100 2.300a1.300 1.300 0 0 1 1.800 0l4.800 4.800a1.300 1.300 0 0 1 0 1.800l-4.800 4.800a1.300 1.300 0 0 1-1.800 0L2.300 8.900a1.300 1.300 0 0 1 0-1.800z"), line("M6 5.200l4 3.600M7.800 6.800v3.700"), dot(7.800, 10.600, 0.400), dot(10.200, 9, 0.400));
export const DockerFile = toned("blue", line("M4 5.500h2v2H4zM6 5.500h2v2H6zM8 5.500h2v2H8zM6 3.500h2v2H6zM8 3.500h2v2H8z"), soft("M1.700 8.500h10.600c.8 0 1.400-.5 1.700-1.300.4.5.4 1.200 0 1.700-.5.600-1.200.700-1.900.700-.9 2.300-2.800 3.600-5.400 3.600-3.100 0-4.800-1.700-5-4.700z"));
export const HttpFile = toned("blue", soft("m2.600 7.300 10.700-4.700-4.700 10.700-1.700-4.200z"), line("M6.900 9.100 13 2.900"));
export const KeyFile = toned("yellow", soft(ring(5.200, 10.800, 2.700)), line("m7.200 8.800 5.900-5.900M10.700 5.300l1.900 1.900M9 7l1.300 1.300"));
export const LicenseFile = toned("grey", soft(page), soft(ring(7.800, 7.700, 1.900)), line("m6.900 9.500-.4 2.700 1.300-.8 1.300.800-.4-2.700"));
export const PdfFile = toned("red", soft(page), line(`${corner}M5.500 11.500c2-1.700 2.700-3.600 2.600-4.700-.1-.700-.9-.6-.9.1 0 1.500 1.600 3.300 3.300 3.500.7.100.7-.7 0-.8-1.400-.2-3.300.5-5 1.900z`));
export const BinaryFile = toned("grey", soft(page), line("M6.200 7v3.500M8.500 7h1.300v3.500H8.500z"));
export const JavaFile = toned("orange", soft("M2.800 7h7.700v2.700a2.900 2.900 0 0 1-2.900 2.900H5.700a2.900 2.900 0 0 1-2.900-2.900z"), line("M10.500 7.700h.8a1.600 1.600 0 0 1 0 3.200h-.9M5.300 5c-.900-1.200 1-1.500.2-2.800M8 5c-.9-1.200 1-1.500.2-2.800"));
export const BundleFile = toned("teal", soft(disc), line("M2.300 8h11.400M8 2.200c1.700 1.600 2.600 3.600 2.600 5.800S9.700 12.200 8 13.800C6.300 12.200 5.400 10.200 5.400 8S6.300 3.800 8 2.200z"));

// ---- kinds of declarations ---------------------------------------------------------

const node = ring(8, 8, 6.200);
const letter = {
  C: "M10 6.200A2.700 2.700 0 1 0 10 9.800",
  I: "M6.700 5.400h2.600M8 5.400v5.200M6.700 10.600h2.600",
  E: "M9.800 5.400H6.500v5.200h3.300M6.500 8h2.800",
  R: "M6.300 10.600V5.400h2a1.600 1.600 0 0 1 0 3.200h-2M8.500 8.600l1.300 2",
  at: "M9.600 8a1.600 1.600 0 1 1-3.200 0 1.600 1.600 0 0 1 3.200 0zM9.600 6.500v2c0 1.300 1.700 1.200 1.700-.5A3.300 3.300 0 1 0 9.900 10.700",
  m: "M4.900 10.300V6.700M4.900 8c.2-.800.700-1.300 1.500-1.300s1.300.5 1.300 1.400v2.200M7.700 8c.200-.8.7-1.300 1.500-1.300s1.400.5 1.400 1.400v2.200",
  f: "M9.700 5.400c-1.200-.4-2 .2-2 1.400v4M6.300 7.700h3",
  c: "M9.600 6.800a2.100 2.100 0 1 0 0 2.400",
  p: "M6.400 11.600V6.600M6.400 8.400a1.800 1.800 0 1 0 3.600 0 1.800 1.800 0 1 0-3.600 0z",
  v: "M6 6.300 8 10.300l2-4",
  slash: "m6.500 11 3-6",
  S: "M9.700 6.300c-.2-.700-.8-1.100-1.700-1.100-1 0-1.700.500-1.700 1.300 0 1.900 3.500.9 3.500 2.900 0 .900-.8 1.400-1.800 1.400s-1.700-.400-2-1.200",
  bean: "M10.200 5.600c.4 2.700-.6 4.700-2.700 4.700a1.900 1.900 0 0 1-2-1.900c0-2.200 2.500-1.800 4.700-2.800z",
};
const badge = (tone: Tone, d: string) => draw(16, [soft(node, tone), line(d, tone)]);
export const ClassNode = badge("blue", letter.C);
export const AbstractClassNode = draw(16, [dashed(node, "blue"), line(letter.C, "blue")]);
export const InterfaceNode = badge("green", letter.I);
export const EnumNode = badge("orange", letter.E);
export const RecordNode = badge("purple", letter.R);
export const AnnotationNode = badge("green", letter.at);
export const MethodNode = badge("pink", letter.m);
export const FieldNode = badge("orange", letter.f);
export const ConstantNode = badge("yellow", letter.c);
export const VariableNode = badge("teal", letter.v);
export const ParameterNode = badge("purple", letter.p);
export const StaticNode = badge("yellow", letter.S);
export const FunctionNode = badge("pink", letter.f);
export const EndpointNode = badge("teal", letter.slash);
export const BeanNode = badge("green", letter.bean);
export const ExceptionNode = draw(16, [soft(node, "red"), line("M8.600 4.700 6 8.400h1.900L7.400 11.300 10 7.600H8.100z", "red")]);
export const TestNode = draw(16, [soft(node, "blue"), line(letter.C, "blue"), solid("M11.200 1.300v3.600l2.800-1.800z", "green")]);
export const MainNode = draw(16, [soft(node, "blue"), line(letter.C, "blue"), solid("M10.800 9.800v4.400l3.600-2.200z", "green")]);
export const PropertyNode = toned("teal", soft(ring(5.200, 10.800, 2.700)), line("m7.200 8.800 5.900-5.900M10.700 5.300l1.900 1.900M9 7l1.300 1.300"));
export const SnippetNode = toned("grey", line("M5 4.500 2 8l3 3.500M11 4.500 14 8l-3 3.500M9 4l-2 8"));
export const ValueNode = toned("grey", line("M4.500 6h7M4.500 10h7"));
export const ConditionNode = toned("teal", line("M5 5.500h6M5 8h6M5 10.500h6"));
/** Who may use a declaration, beside its own sign. */
export const PublicMark = toned("green", line("M5.500 7.500V5.700a2.500 2.500 0 0 1 4.700-1.200"), soft(box(4, 7.500, 8, 5.500, 1.200)));
export const PrivateMark = toned("red", line("M5.500 7.500V5.500a2.500 2.500 0 0 1 5 0v2"), soft(box(4, 7.500, 8, 5.500, 1.200)));
export const ProtectedMark = toned("yellow", soft(ring(5.600, 10.400, 2.300)), line("m7.300 8.700 5-5M10.300 5.700l1.600 1.600"));
export const PackageMark = toned("grey", line(ring(8, 8, 3)));
/** A method that stands in for another, and one that others stand in for. */
export const OverridesMark = icon(soft(ring(8, 8, 5.500), "red"), line("M8 10.800V5.500M5.800 7.500 8 5.300l2.200 2.200", "red"));
export const OverriddenMark = icon(soft(ring(8, 8, 5.500), "blue"), line("M8 5.200v5.300M5.800 8.500 8 10.700l2.200-2.200", "blue"));
export const ImplementsMark = icon(soft(ring(8, 8, 5.500), "green"), line("M8 10.800V5.500M5.800 7.500 8 5.300l2.200 2.200", "green"));
export const ImplementedMark = icon(soft(ring(8, 8, 5.500), "green"), line("M8 5.200v5.300M5.800 8.500 8 10.700l2.200-2.200", "green"));

// ---- tool windows ------------------------------------------------------------------

export const ProjectTool = tool(line("M2.500 5.700A1.700 1.700 0 0 1 4.200 4h3.200c.5 0 .9.200 1.200.6l1 1.100c.3.300.700.500 1.200.500h5a1.700 1.700 0 0 1 1.700 1.700v6.400a1.700 1.700 0 0 1-1.700 1.700H4.200a1.700 1.700 0 0 1-1.700-1.700z"));
export const CommitTool = tool(line(`${ring(10, 10, 3.700)}M1.800 10h4.500M13.700 10h4.500`));
export const StructureTool = tool(line(`${box(2.500, 2.800, 6, 4.400, 1.300)}${box(11.500, 7.800, 6, 4.400, 1.300)}${box(11.500, 13.300, 6, 4, 1.300)}M5.500 7.200v7.100a1 1 0 0 0 1 1h5M5.500 10h6`));
export const BookmarkTool = tool(line("M6 2.800h8a1.300 1.300 0 0 1 1.300 1.300v12.800L10 13.300l-5.300 3.600V4.100A1.300 1.300 0 0 1 6 2.800z"));
export const FindTool = tool(line(`${ring(8.900, 8.900, 5.400)}M12.900 12.900l4 4`));
export const RunTool = tool(line("M6 4.300v11.400a.8.800 0 0 0 1.230.680l8.900-5.700a.8.800 0 0 0 0-1.360l-8.900-5.700A.8.800 0 0 0 6 4.300z"));
export const DebugTool = tool(line("M10 7c2.500 0 4 1.800 4 4.400v1c0 2.800-1.600 4.600-4 4.600s-4-1.800-4-4.600v-1C6 8.800 7.500 7 10 7zM7.400 7.600V6.500a2.600 2.600 0 0 1 5.200 0v1.100M6 11.700H2.800M17.200 11.700H14M6.400 14.500l-2.500 2M13.600 14.500l2.500 2M6.600 9.100 4.100 6.900M13.400 9.100l2.500-2.200M10 10.500v6.300"));
export const ProblemsTool = tool(line(`${ring(10, 10, 7.200)}M10 6.300v4.600`), dot(10, 13.600, 0.450));
export const TerminalTool = tool(line(`${box(2.500, 3.500, 15, 13, 2.200)}M5.800 7.300l2.700 2.600-2.700 2.600M10.300 13h4`));
export const GitTool = tool(line(`${ring(6, 4.700, 2)}${ring(6, 15.300, 2)}${ring(14.300, 7, 2)}M6 6.700v6.600M14.300 9c0 2.800-2.700 3.100-4.900 3.300-2.100.200-3.400.600-3.400 1.100`));
export const MavenTool = tool(line("M3 15V6M3 9.300C3.500 7.100 4.800 6 6.600 6c1.900 0 3 1.200 3 3.200V15M9.600 9.300C10.100 7.100 11.500 6 13.300 6c2 0 3.200 1.200 3.200 3.200V15"));
export const GradleTool = tool(line("M16.200 6.500A7.200 7.200 0 1 0 17.200 11H11.500v2.300"));
export const DatabaseTool = tool(line("M3.500 5.200c0-1.500 2.900-2.700 6.500-2.700s6.500 1.200 6.500 2.700v9.600c0 1.500-2.900 2.700-6.500 2.700s-6.500-1.200-6.500-2.700zM3.500 5.200c0 1.500 2.900 2.700 6.500 2.700s6.500-1.200 6.500-2.700M3.500 10c0 1.500 2.900 2.700 6.500 2.700s6.500-1.200 6.500-2.700"));
export const GraphTool = tool(line(`${box(7, 2.500, 6, 4.500, 1.300)}${box(2.500, 13, 6, 4.500, 1.300)}${box(11.500, 13, 6, 4.500, 1.300)}M10 7v3M5.500 13v-1.700A1.300 1.300 0 0 1 6.800 10h6.400a1.300 1.300 0 0 1 1.300 1.300V13`));
export const EndpointsTool = tool(line(`${ring(10, 10, 7.200)}M2.800 10h14.400M10 2.800c2.100 2 3.200 4.500 3.200 7.200s-1.100 5.200-3.200 7.200c-2.100-2-3.200-4.500-3.200-7.200S7.900 4.800 10 2.800z`));
export const HttpTool = tool(line("m3 9.200 13.600-6-6 13.600-2.200-5.400zM8.400 11.400l7.800-7.800"));
export const BellTool = tool(line("M5.300 8.600a4.700 4.700 0 0 1 9.400 0c0 3.400 1 4.400 1.800 5.400h-13c.8-1 1.800-2 1.800-5.400zM8.400 16.700a1.800 1.800 0 0 0 3.200 0"));
export const TodoTool = tool(line("m2.800 5.200 1.500 1.500 2.700-3M2.800 13.200l1.500 1.500 2.700-3M10.500 5.500h7M10.500 13.500h7"));
export const ServicesTool = tool(line("M10 2.300 16.700 6v8L10 17.700 3.300 14V6z"), solid("M8.300 7.700v4.600l3.800-2.300z"));
export const PluginsTool = tool(line("M7.700 5.200v-.700a1.900 1.900 0 1 1 3.800 0v.700h2.900a1.300 1.300 0 0 1 1.300 1.300v2.900h-.700a1.900 1.900 0 1 0 0 3.800h.700v2.500a1.300 1.300 0 0 1-1.300 1.300H4.200a1.300 1.300 0 0 1-1.300-1.300V6.500a1.300 1.300 0 0 1 1.300-1.300z"));
export const HierarchyTool = tool(line(`${ring(10, 4.500, 2)}${ring(4.500, 15.500, 2)}${ring(15.500, 15.500, 2)}M10 6.500v3.500M4.500 13.500V12a2 2 0 0 1 2-2h7a2 2 0 0 1 2 2v1.500`));
export const GearTool = tool(line(`M8.700 2.800h2.600l.45 2 1.300.75 1.950-.620 1.300 2.260-1.500 1.380v1.500l1.500 1.380-1.300 2.260-1.950-.620-1.300.75-.45 2H8.700l-.45-2-1.300-.75-1.950.620-1.300-2.260 1.500-1.380v-1.500L3.700 7.190 5 4.930l1.950.620 1.300-.75z${ring(10, 9.300, 2.200)}`));
