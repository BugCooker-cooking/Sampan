// Every picture in the interface, drawn for it. A thing is made of two planes of
// one colour, a light one and a dark one, like the folded sail of the logo, and
// has no outline. What stands for something to do is made of lines.
//
// Files are square tiles with their mark on them. So are types, while what
// belongs to a type is round: one can tell them apart before reading the letter.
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
  look: "line" | "bold" | "soft" | "solid" | "dashed" | "plane" | "full";
  tone?: Tone;
}

/** Only a line. */
const line = (d: string, tone?: Tone): Shape => ({ d, look: "line", tone });
/** A stronger one, for a mark on a plane. */
const bold = (d: string, tone?: Tone): Shape => ({ d, look: "bold", tone });
/** The light side of a thing. */
const plane = (d: string, tone?: Tone): Shape => ({ d, look: "plane", tone });
/** Its dark side. */
const full = (d: string, tone?: Tone): Shape => ({ d, look: "full", tone });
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
/** What files and types are drawn on, and the same with a corner cut out for a second mark. */
const tile = box(1.5, 1.5, 13, 13, 3.900);
const cut = "M5.400 1.500h5.200a3.900 3.900 0 0 1 3.900 3.900v3.520A4.100 4.100 0 0 0 8.920 14.500H5.400a3.900 3.900 0 0 1-3.900-3.900V5.400a3.900 3.900 0 0 1 3.900-3.900z";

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

/** What an agent has changed: more here, less there. */
export const ActivityTool = tool(
  plane("M5.700 1.900h5.400c.7 0 1.350.3 1.850.75l1.450 1.450c.5.500.750 1.150.750 1.850v3.200a5.400 5.400 0 0 0-3.900 8.850H5.700A2.700 2.700 0 0 1 3 15.300V4.600a2.700 2.700 0 0 1 2.700-2.700z"),
  line("M6.200 7.300h4.600M8.500 5v4.600M6.200 13h2.300"),
  full("M15.300 10.500c.350 2.250 1.350 3.250 3.600 3.600-2.250.350-3.250 1.350-3.600 3.600-.350-2.250-1.350-3.250-3.600-3.600 2.250-.350 3.250-1.350 3.600-3.600z"),
);
export const Pulse = icon(line("M1.500 8.500h2.700l1.900-5 2.600 9 1.900-5.500 1 1.500h2.900"));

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

const disc = ring(8, 8, 6.400);
export const Circle = icon(line(ring(8, 8, 5.800)));
export const CircleCheck = icon(plane(disc), bold("m5.300 8.300 1.900 1.900 3.500-4"));
export const CircleX = icon(plane(disc), bold("m6 6 4 4M10 6l-4 4"));
export const CircleMinus = icon(plane(disc), bold("M5.300 8h5.400"));
export const CircleSlash = icon(plane(disc), bold("m4.600 11.400 6.800-6.800"));
export const CircleDot = icon(plane(disc), full(ring(8, 8, 2.700)));
export const CirclePause = icon(plane(disc), bold("M6.400 5.900v4.200M9.600 5.900v4.200"));
export const CircleAlert = icon(plane(disc), bold("M8 4.700v3.700"), full(ring(8, 11, 0.950)));
export const CircleHelp = icon(plane(disc), bold("M6.200 6.300a1.800 1.800 0 1 1 2.600 1.600c-.5.250-.8.600-.8 1.100"), full(ring(8, 11.300, 0.950)));
export const Info = icon(plane(disc), bold("M8 7.500v3.600"), full(ring(8, 5, 0.950)));
export const TriangleAlert = icon(plane("M6.350 2.900a1.900 1.900 0 0 1 3.300 0l4.600 8a1.900 1.900 0 0 1-1.650 2.850H3.400a1.900 1.900 0 0 1-1.650-2.850z"), bold("M8 5.700v2.900"), full(ring(8, 11, 0.950)));
export const OctagonX = icon(plane("M6 1.600h4c.5 0 .9.200 1.250.500l2.650 2.650c.300.350.5.750.5 1.250v4c0 .5-.2.900-.5 1.250l-2.650 2.650c-.350.300-.750.5-1.250.5H6c-.5 0-.9-.2-1.250-.5L2.100 11.250C1.800 10.900 1.600 10.500 1.600 10V6c0-.5.200-.9.500-1.250L4.750 2.100C5.100 1.800 5.500 1.600 6 1.600z"), bold("m6.100 6.100 3.800 3.800M9.900 6.100 6.100 9.900"));
export const Spinner = icon(line("M8 2.500A5.500 5.500 0 1 1 2.500 8"));
export const Lock = icon(soft(box(3.500, 7, 9, 6.500, 1.400)), line("M5.500 7V5a2.500 2.500 0 0 1 5 0v2"));
export const Unlock = icon(soft(box(3.500, 7, 9, 6.500, 1.400)), line("M5.500 7V5a2.500 2.500 0 0 1 4.800-.9"));
export const Star = icon(soft("M7.100 1.900a1 1 0 0 1 1.800 0l1.500 3 3.300.500a1 1 0 0 1 .550 1.700l-2.400 2.300.6 3.300a1 1 0 0 1-1.450 1.050L8 12.200l-3 1.550a1 1 0 0 1-1.450-1.050l.6-3.300-2.400-2.300a1 1 0 0 1 .550-1.700l3.300-.5z"));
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
export const HotSwap = toned("orange", plane("M8 14.600c3.100 0 5.200-2 5.200-4.800 0-3.300-2.800-4.500-3.200-8.300-2.300 1.100-3.400 3-3.200 5.100-.8-.3-1.300-1-1.500-1.800C3.900 6 2.800 7.700 2.800 9.800c0 2.800 2.100 4.800 5.200 4.800z"), full("M8 14.600c1.700 0 2.800-1 2.800-2.500 0-1.600-1.300-2.200-1.600-4C7.700 8.900 5.200 10 5.200 12.100c0 1.500 1.100 2.500 2.800 2.500z"));
export const Bolt = icon(soft("M9.300 1.700c.4-.6 1.200-.3 1.100.400l-.6 4.300h2.600c.7 0 1.100.8.700 1.300l-6.300 7.200c-.500.5-1.300.1-1.200-.500l.7-4.800H3.700c-.7 0-1.100-.7-.7-1.300z"));
export const BreakpointList = icon(dot(4, 4.500, 1.300, "red"), dot(4, 11.500, 1.300, "red"), line("M8 4.500h5.500M8 11.500h5.500"));
export const MuteBreakpoints = icon(soft(ring(8, 8, 4.300)), line("m2.800 13.200 10.400-10.400"));
export const Watch = icon(soft(ring(4.600, 9.500, 2.400)), soft(ring(11.400, 9.500, 2.400)), line("M7 9.200c.6-.500 1.400-.500 2 0M2.200 9.300l1.300-5M13.800 9.300l-1.300-5"));
export const Hammer = icon(soft("m6.300 5.300 2.600-2.600c.300-.3.700-.3 1-.1l3.500 2.500c.4.300.4.800.1 1.100L12 7.800c-.300.300-.700.300-1 0l-.9-.9z"), line("M8.200 5.900 2.900 11.200a1.100 1.100 0 0 0 1.600 1.600l5.300-5.300"));
export const Coverage = icon(plane("M7.300 1.700a2 2 0 0 1 1.400 0l3.800 1.400A1.500 1.500 0 0 1 13.500 4.500V8c0 3-1.900 5.200-4.900 6.300a1.800 1.800 0 0 1-1.200 0C4.400 13.200 2.500 11 2.500 8V4.500a1.500 1.500 0 0 1 1-1.400z"), bold("m5.500 8 1.800 1.800 3.200-3.600"));

// ---- doing things --------------------------------------------------------------

export const Search = icon(line(`${ring(7.100, 7.100, 4.400)}M10.400 10.400l3.200 3.200`));
export const Prompt = icon(line("m2.5 3.5 4.5 4.5-4.5 4.5M8.5 12.5h5"));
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
export const Clock = icon(plane(disc), bold("M8 4.600V8l2.300 1.500"));
export const History = icon(line("M2.800 8a5.200 5.200 0 1 0 1.700-3.850L2.800 5.700M2.800 2.600v3.100h3.100M8 5.300V8l1.900 1.300"));
export const Maven = toned("blue", plane(tile), bold("M4.700 10.700V6.300M4.700 7.900c.2-1.050.8-1.650 1.650-1.650 1 0 1.600.600 1.600 1.700v2.750M7.950 7.900c.2-1.050.8-1.650 1.650-1.650 1 0 1.650.600 1.650 1.700v2.750"));
export const Gradle = toned("teal", plane(tile), bold("M10.600 5.900A3.300 3.300 0 1 0 11.300 8.400H8.500"));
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
/** More above, less below. */
export const DiffFile = icon(plane(tile), bold("M8 3.900v4M6 5.900h4M6 11h4"));
/** One thing, and what hangs on it. */
export const Relations = icon(line(`${ring(3.700, 8, 1.900)}${ring(12.200, 3.700, 1.900)}${ring(12.200, 12.300, 1.900)}M5.400 7.150l5.100-2.600M5.400 8.850l5.100 2.600`));
export const Conflict = toned("red", line("M3 3.500h3.200L8 8l1.800-4.500H13M8 8v5M6 11.200 8 13l2-1.800"));

// ---- things ----------------------------------------------------------------------

const page = "M4.500 1.900h4.600l3.400 3.400v7.300a1.500 1.500 0 0 1-1.500 1.500H4.500A1.500 1.500 0 0 1 3 12.600V3.400a1.500 1.500 0 0 1 1.500-1.500z";
export const Page = icon(plane("M4.900 1.500h3.600v2.600a2 2 0 0 0 2 2H13v5.700a2.700 2.700 0 0 1-2.700 2.700H4.900a2.200 2.200 0 0 1-2.200-2.200V3.700a2.200 2.200 0 0 1 2.200-2.200z"), full("M9.600 1.700c.200.1.400.250.600.4l2.300 2.300c.150.150.3.350.4.600h-2.300a1 1 0 0 1-1-1z"));
export const CodePage = icon(soft(page), line("M6.600 7.200 5 9l1.600 1.800M9 7.200 10.600 9 9 10.800"));
export const PageSearch = icon(line("M12.500 6.500V5.300L9.100 1.900H4.500A1.500 1.500 0 0 0 3 3.400v9.200a1.500 1.500 0 0 0 1.500 1.500H6M8.900 2v2.500a1 1 0 0 0 1 1h2.500"), soft(ring(9.800, 10.300, 2.400)), line("m11.600 12.100 1.900 1.900"));
export const Console = toned("blue", plane(tile), bold("M4.900 5.700 7.100 8l-2.200 2.300M8.500 10.500h2.700"));
export const Log = icon(plane(tile), bold("M5 5.500h6M5 8h6M5 10.500h3.500"));
export const Box = icon(soft("M8 1.900 13.500 4.800v6.400L8 14.100 2.500 11.200V4.800z"), line("M2.700 4.900 8 7.700l5.300-2.800M8 7.700v6.200"));
export const BoxPlus = icon(line("M13.500 7V4.800L8 1.900 2.500 4.800v6.400L8 14.100M2.700 4.900 8 7.700l5.300-2.800M8 7.700v6.200M12 9.500v4.500M9.750 11.750h4.500"));
export const Books = icon(full(box(2, 2.300, 3.400, 11.400, 1.200)), plane(box(6.200, 2.300, 3.400, 11.400, 1.200)), full("M10.400 4a1 1 0 0 1 .750-1.200l1-.250a1 1 0 0 1 1.200.750l1.900 8.100a1 1 0 0 1-.750 1.200l-1 .250a1 1 0 0 1-1.200-.750z"));
export const Server = icon(full(box(1.800, 2, 12.400, 5.300, 1.900)), plane(box(1.800, 8.700, 12.400, 5.300, 1.900)), bold("M4.900 11.350h1.500"));
export const Globe = icon(plane(disc), line("M2 8h12M8 1.900c1.900 1.700 2.900 3.800 2.900 6.100S9.900 12.400 8 14.100C6.100 12.400 5.100 10.300 5.100 8S6.100 3.600 8 1.900z"));
export const Key = icon(soft(ring(5.200, 10.800, 2.700)), line("m7.200 8.800 5.900-5.900M10.700 5.300l1.900 1.900M9 7l1.300 1.300"));
const cylinder = [
  plane("M2.300 4.700h11.400v7c0 1.550-2.550 2.800-5.700 2.800s-5.700-1.250-5.700-2.800z"),
  full("M2.300 4.300c0-1.550 2.550-2.800 5.700-2.800s5.700 1.250 5.700 2.800S11.150 7.100 8 7.100 2.300 5.850 2.300 4.300z"),
  line("M2.700 9.200c.6 1.150 2.750 2 5.300 2s4.700-.850 5.300-2"),
];
export const Database = icon(...cylinder);
/** The first row of a table, or the frame of a view. */
const head = "M1.800 6V5a3 3 0 0 1 3-3h6.400a3 3 0 0 1 3 3v1z";
const table = [plane(box(1.800, 2, 12.400, 12, 3)), full(head), line("M6.200 6.800v6.500M2.500 10h11")];
const view = [plane(box(1.800, 2, 12.400, 12, 3)), full(head), bold("M5 8.900h6M5 11.300h3.300")];
const column = [plane("M4.800 2h.7v12h-.7a3 3 0 0 1-3-3V5a3 3 0 0 1 3-3zM10.500 2h.7a3 3 0 0 1 3 3v6a3 3 0 0 1-3 3h-.7z"), full("M6.300 2h3.400v12H6.300z")];
const layers = [
  full("M7.200 1.800a1.800 1.800 0 0 1 1.600 0l4.900 2.450a.8.800 0 0 1 0 1.430L8.800 8.150a1.800 1.800 0 0 1-1.600 0L2.300 5.680a.8.800 0 0 1 0-1.430z"),
  plane("m2.300 7.300 4.300 2.150a3.100 3.100 0 0 0 2.800 0l4.300-2.150.200.1a.8.800 0 0 1 0 1.430l-5.100 2.550a1.800 1.800 0 0 1-1.600 0L2.100 8.830a.8.800 0 0 1 0-1.430zM2.300 10.450l4.300 2.150a3.100 3.100 0 0 0 2.800 0l4.300-2.150.200.1a.8.800 0 0 1 0 1.430l-5.100 2.550a1.800 1.800 0 0 1-1.600 0l-5.100-2.550a.8.800 0 0 1 0-1.430z"),
];
export const Table = icon(...table);
export const View = icon(...view);
export const Column = icon(...column);
export const Layers = icon(...layers);
export const TableNode = toned("blue", ...table);
export const ViewNode = toned("purple", ...view);
export const ColumnNode = toned("teal", ...column);
export const SchemaNode = toned("orange", ...layers);
export const Columns = icon(...column);
export const Graph = icon(full(box(5, 1.500, 6, 4.300, 1.500)), plane(box(1.200, 10.200, 6, 4.300, 1.500)), plane(box(8.800, 10.200, 6, 4.300, 1.500)), line("M8 6.200v1.900M4.200 9.700v-.4a1.200 1.200 0 0 1 1.200-1.200h5.200a1.200 1.200 0 0 1 1.200 1.200v.4"));
export const Plan = icon(soft(ring(3.800, 8, 1.700)), soft(ring(12, 3.900, 1.700)), soft(ring(12, 12.100, 1.700)), line("M5.500 8h1.500c1.800 0 1.500-4.100 3.300-4.100M7 8c1.800 0 1.500 4.100 3.300 4.100"));
export const Coffee = icon(soft("M2.800 5.800h8v3.700a3 3 0 0 1-3 3h-2a3 3 0 0 1-3-3z"), line("M10.800 6.500h.900a1.700 1.700 0 0 1 0 3.400h-.9M5.200 1.900v1.700M8.400 1.900v1.700M2.500 14.200h8.600"));
export const Leaf = toned("green", plane(tile), full("M11.500 4.500c.5 4.200-1 7.100-4.100 7.100a2.900 2.900 0 0 1-3-2.900c0-3.200 3.700-2.400 7.100-4.200z"));
export const Flask = toned("teal", plane("M5.700 2.100h4.600v4l3 5.300a1.800 1.800 0 0 1-1.550 2.700h-7.500a1.800 1.800 0 0 1-1.550-2.700l3-5.300z"), full("M4.300 9.300h7.400l1.500 2.600a1.500 1.500 0 0 1-1.300 2.200H4.100a1.500 1.500 0 0 1-1.300-2.200z"), bold("M5.300 1.900h5.400"));
export const Window = icon(plane(tile), full("M1.500 5.700v-.3a3.900 3.900 0 0 1 3.900-3.900h5.200a3.900 3.900 0 0 1 3.900 3.900v.3z"));
export const Remote = icon(full(box(1.500, 8.700, 6.600, 5.400, 1.700)), plane(box(7.900, 1.900, 6.600, 5.400, 1.700)), line("M4.800 8.200V6.200a1.500 1.500 0 0 1 1.500-1.500h1.100M11.200 7.800v2a1.500 1.500 0 0 1-1.500 1.500H8.600"));
export const Tomcat = toned("yellow", plane("M2.700 6.200 2.300 2.300c0-.5.500-.8.900-.5l2.500 1.800a7.400 7.400 0 0 1 4.600 0l2.500-1.800c.400-.3.900 0 .9.500l-.4 3.900c.7 1.100 1.100 2.200 1.100 3.300 0 2.800-2.800 4.700-6.400 4.700s-6.400-1.900-6.400-4.700c0-1.100.4-2.200 1.100-3.300z"), full(ring(5.600, 8.600, 1)), full(ring(10.400, 8.600, 1)), line("m7.200 10.900.8.600.8-.6"));
export const TestTree = icon(soft(box(2.500, 2.500, 4, 3.500, 0.900)), soft(box(9.500, 6.250, 4, 3.500, 0.900)), soft(box(9.500, 10.800, 4, 3, 0.900)), line("M4.500 6v6.300h5M4.500 8h5"));
export const Boxes = icon(plane(box(1.600, 8.600, 5.900, 5.900, 1.700)), plane(box(8.500, 8.600, 5.900, 5.900, 1.700)), full(box(5.050, 1.700, 5.900, 5.900, 1.700)));
export const Bookmark = icon(soft("M4.500 2.500h7a1 1 0 0 1 1 1v10.300L8 10.700l-4.500 3.100V3.500a1 1 0 0 1 1-1z"));
export const Todo = icon(line("m2.300 4.200 1.200 1.200 2.200-2.400M2.300 10.700l1.200 1.200 2.200-2.400M8.500 4.500h5M8.500 11h5"));
export const Shapes = icon(full("M7.100 2.300a1 1 0 0 1 1.800 0l1.900 3.300A1 1 0 0 1 9.900 7.100H6.100a1 1 0 0 1-.9-1.500z"), plane(box(1.700, 8.700, 5.600, 5.600, 1.600)), plane(ring(11.500, 11.500, 2.900)));

// ---- folders ---------------------------------------------------------------------

const flap = "M1.500 6.700v-2a2 2 0 0 1 2-2h2.300c.5 0 1 .2 1.350.6l.6.700c.2.200.5.350.8.350h3.950a2 2 0 0 1 2 2v.350a2.200 2.200 0 0 0-1.600-.7H3.100a2.200 2.200 0 0 0-1.600.7z";
const front = box(1.500, 5.300, 13, 8.300, 2.200);
/** The front with a place left free for a mark at its foot. */
const marked = "M3.700 5.300h8.600a2.200 2.200 0 0 1 2.200 2.200v1.420a4.100 4.100 0 0 0-5.350 4.680H3.700a2.200 2.200 0 0 1-2.200-2.200V7.500a2.200 2.200 0 0 1 2.200-2.200z";
const badge = full(box(10.300, 10.200, 4.200, 4.200, 1.300));
const open = [
  full("M1.500 12V4.700a2 2 0 0 1 2-2h2.300c.5 0 1 .2 1.350.6l.6.700c.2.200.5.350.8.350h2.750a2 2 0 0 1 2 2v.250H5.600a2.700 2.700 0 0 0-2.500 1.700z"),
  plane("M3.900 8.700a1.700 1.700 0 0 1 1.600-1.100h8.300a1.200 1.200 0 0 1 1.130 1.600l-1.200 3.300a1.700 1.700 0 0 1-1.600 1.100H3.200a1.500 1.500 0 0 1-1.400-2z"),
];
export const Folder = toned("grey", plane(front), full(flap));
export const FolderOpened = toned("grey", ...open);
export const FolderSources = toned("blue", plane(front), full(flap));
export const FolderTests = toned("green", plane(front), full(flap));
export const FolderResources = toned("purple", plane(front), full(flap));
export const FolderTestResources = toned("green", plane(marked), full(flap), bold("M10.900 10.700h3.600M10.900 13.300h3.600", "purple"));
export const FolderModule = toned("blue", plane(marked), full(flap), badge);
export const FolderExcluded = toned("orange", plane(front), full(flap));
export const FolderPackage = toned("grey", plane(front), full(flap), full(ring(8, 9.500, 1.500)));
export const OpenFolder = icon(...open);
const outline = "M8.300 13H3.500A1.500 1.500 0 0 1 2 11.500v-7A1.500 1.500 0 0 1 3.500 3h2.600c.400 0 .800.200 1.100.500l.9 1c.2.200.5.400.9.400h3.500A1.500 1.500 0 0 1 14 6.400v1.900";
export const FolderUp = icon(line(outline), line("M11.500 14.200V10M9.700 11.800l1.800-1.800 1.800 1.800"));
export const FolderPlus = icon(line(outline), line("M11.500 9.700v4.600M9.200 12h4.600"));
export const FolderTree = icon(line("M3.500 2.500v8.300a1 1 0 0 0 1 1h3M3.500 5h4"), soft(box(7.500, 3.200, 6, 3.600, 0.900)), soft(box(7.500, 10, 6, 3.600, 0.900)));

// ---- kinds of files --------------------------------------------------------------

const angles = "M6.200 5.700 4.100 8l2.100 2.300M9.800 5.700 11.900 8l-2.100 2.300";
const hash = "M6.900 4.800 6.100 11.200M9.900 4.800 9.100 11.200M4.900 6.700h6.500M4.600 9.300h6.500";
const plan = [plane("M13.800 2.200 2.500 6.500c-.8.300-.8 1.400 0 1.700l4.200 1.500z"), full("M13.800 2.200 6.700 9.700l1.600 4c.300.8 1.400.8 1.700 0z")];
const keyShape = [plane(ring(5.300, 10.700, 3.600)), full(ring(5.300, 10.700, 1.300)), bold("m8 8 5.400-5.400M11.200 4.800l1.700 1.700")];
export const TextFile = toned("grey", plane(tile), bold("M5 5.500h6M5 8h6M5 10.500h3.500"));
export const XmlFile = toned("orange", plane(tile), bold(angles));
export const HtmlFile = toned("orange", plane("M2.900 1.500h10.200a1 1 0 0 1 1 1.100l-.9 9.500a1.500 1.500 0 0 1-1 1.300l-3.600 1.200a2 2 0 0 1-1.200 0l-3.600-1.200a1.500 1.500 0 0 1-1-1.300l-.9-9.500a1 1 0 0 1 1-1.100z"), bold("M10.600 5H5.500l.2 2.800h4.700L10.100 10.700 8 11.400l-2.100-.7"));
export const MapperFile = draw(16, [plane(cut, "orange"), bold("M6 4.700 4 6.900l2 2.200M8.800 4.700l2 2.200", "orange"), plane("M9.500 11h6v2.700c0 .8-1.350 1.450-3 1.450s-3-.650-3-1.450z", "blue"), full("M9.500 10.800c0-.8 1.350-1.450 3-1.450s3 .650 3 1.450-1.350 1.450-3 1.450-3-.650-3-1.450z", "blue")]);
export const YamlFile = toned("purple", plane(tile), full(ring(5.100, 5.500, 0.900)), full(ring(5.100, 8, 0.900)), full(ring(5.100, 10.500, 0.900)), bold("M7.600 5.500h3.500M7.600 8h3.500M7.600 10.500h2"));
export const ConfigFile = toned("purple", plane(tile), bold("M4.600 6.100h6.800M4.600 9.900h6.800"), full(ring(9.500, 6.100, 1.700)), full(ring(6.500, 9.900, 1.700)));
export const SpringFile = Leaf;
export const JsonFile = toned("yellow", plane(tile), bold("M6.700 4.900c-.9 0-1.250.450-1.250 1.200v.8c0 .650-.3 1.100-1 1.100.7 0 1 .450 1 1.100v.8c0 .750.350 1.200 1.250 1.200M9.300 4.900c.9 0 1.250.450 1.250 1.200v.8c0 .650.3 1.100 1 1.100-.7 0-1 .450-1 1.100v.8c0 .750-.350 1.200-1.250 1.200"));
export const SqlFile = toned("blue", ...cylinder);
export const MarkdownFile = toned("blue", plane(tile), bold("M4 10.400V5.900l1.900 2.300 1.900-2.300v4.500M10.900 5.900v4M9.400 8.700l1.500 1.600 1.500-1.600"));
export const JsFile = toned("yellow", plane(tile), bold("M6.900 5.800v3.500a1.300 1.300 0 0 1-2.500.400M11.600 6.700c-.2-.650-.7-1-1.450-1s-1.350.4-1.350 1.050c0 1.550 2.900.7 2.900 2.350 0 .750-.6 1.250-1.450 1.250s-1.450-.4-1.650-1.150"));
export const TsFile = toned("blue", plane(tile), bold("M4.200 5.800h3.300M5.850 5.800v4.500M11.600 6.700c-.2-.650-.7-1-1.450-1s-1.350.4-1.350 1.050c0 1.550 2.900.7 2.900 2.350 0 .750-.6 1.250-1.450 1.250s-1.450-.4-1.650-1.150"));
export const VueFile = toned("green", plane("M1.300 2.600h3.200L8 8.700l3.500-6.100h3.200L8.700 13.700a.8.800 0 0 1-1.400 0z"), full("M4.500 2.600h2.200L8 4.900l1.300-2.300h2.200L8 8.700z"));
export const CssFile = toned("blue", plane(tile), bold(hash));
export const ScssFile = toned("pink", plane(tile), bold(hash));
export const ShellFile = toned("green", plane(tile), bold("M4.900 5.700 7.100 8l-2.200 2.300M8.500 10.500h2.700"));
export const ImageFile = toned("teal", plane(tile), full(ring(10.700, 5.400, 1.300)), full("M2 12.300l3.500-4.200a1.100 1.100 0 0 1 1.700 0l1.900 2.300.8-.9a1.100 1.100 0 0 1 1.700 0l2.500 2.900a3.900 3.900 0 0 1-3.500 2.100H5.400A3.900 3.900 0 0 1 2 12.300z"));
export const ArchiveFile = toned("orange", plane(tile), bold("M7.300 1.700h.1M8.700 3.500h.1M7.300 5.300h.1M8.700 7.100h.1"), full(box(6.500, 8.900, 3, 3.600, 1.200)));
export const CsvFile = toned("green", ...table);
export const KotlinFile = toned("purple", plane("M3.300 1.900h9.500a.8.800 0 0 1 .550 1.350L8.600 8l4.750 4.750a.8.800 0 0 1-.550 1.350H3.300a1.300 1.300 0 0 1-1.300-1.300V3.200a1.300 1.300 0 0 1 1.300-1.300z"), full("M3.300 1.900h5L2 8.200v-5a1.300 1.300 0 0 1 1.300-1.300z"));
export const GroovyFile = toned("blue", plane(tile), full("M7.550 4.300a.5.500 0 0 1 .9 0l.9 1.850 2.050.300a.5.500 0 0 1 .280.850l-1.480 1.450.350 2.050a.5.500 0 0 1-.730.530L8 10.350l-1.820.980a.5.500 0 0 1-.730-.530l.350-2.050L4.320 7.300a.5.500 0 0 1 .280-.850l2.050-.300z"));
export const GitFile = toned("red", plane("M6.700 1.900a1.850 1.850 0 0 1 2.600 0l4.800 4.800a1.850 1.850 0 0 1 0 2.600l-4.800 4.800a1.850 1.850 0 0 1-2.600 0L1.900 9.300a1.850 1.850 0 0 1 0-2.600z"), line("M6.800 5.400v5.100M6.900 6c.3 1.500 1.200 2.100 2.900 2.200"), full(ring(6.800, 4.900, 1.250)), full(ring(6.800, 11, 1.250)), full(ring(10.300, 8.200, 1.250)));
export const DockerFile = toned("blue", full(`${box(3.300, 5.500, 2, 2, 0.500)}${box(5.700, 5.500, 2, 2, 0.500)}${box(8.100, 5.500, 2, 2, 0.500)}${box(5.700, 3.100, 2, 2, 0.500)}${box(8.100, 3.100, 2, 2, 0.500)}`), plane("M1.300 8.200h10.900c.8 0 1.300-.5 1.600-1.300.2-.4.7-.3.9.1.4.900.2 2.200-.9 2.700-.4.200-.9.300-1.300.300-1 2.400-3 3.800-5.700 3.800-3.300 0-5.500-1.900-5.900-5.100 0-.300.1-.500.400-.500z"));
export const HttpFile = toned("blue", ...plan);
export const KeyFile = toned("yellow", ...keyShape);
export const LicenseFile = toned("grey", plane(tile), full(ring(8, 6.700, 2.500)), full("M6.500 9.200h3v2.900a.4.400 0 0 1-.650.300L8 11.700l-.850.7a.4.400 0 0 1-.650-.300z"));
export const PdfFile = toned("red", plane(tile), bold("M6 11V5.300h2.200a1.900 1.900 0 0 1 0 3.800H6"));
export const BinaryFile = toned("grey", plane(tile), bold("M5.500 5.800v4.400M8.500 5.800h2v4.400h-2z"));
export const JavaFile = toned("orange", plane(tile), full("M4.300 7.300h6v2a2.500 2.500 0 0 1-2.500 2.500h-1a2.500 2.500 0 0 1-2.500-2.500z"), line("M10.500 8h.4a1.250 1.250 0 0 1 0 2.500h-.6M6 4.200v1.500M8.600 4.200v1.500"));
export const BundleFile = toned("teal", plane(disc), line("M2 8h12M8 1.900c1.900 1.700 2.900 3.800 2.900 6.100S9.900 12.400 8 14.100C6.100 12.400 5.100 10.300 5.100 8S6.100 3.600 8 1.900z"));

// ---- kinds of declarations ---------------------------------------------------------

const letter = {
  C: "M10.200 6.100A2.800 2.800 0 1 0 10.200 9.900",
  I: "M6.700 5.400h2.600M8 5.400v5.200M6.700 10.600h2.600",
  E: "M9.900 5.300H6.400v5.400h3.500M6.400 8h3",
  R: "M6.200 10.700V5.300h2.100a1.650 1.650 0 0 1 0 3.300H6.200M8.500 8.700l1.400 2",
  at: "M9.600 8a1.600 1.600 0 1 1-3.200 0 1.600 1.600 0 0 1 3.200 0zM9.600 6.500v2c0 1.300 1.700 1.200 1.700-.5A3.300 3.300 0 1 0 9.900 10.700",
  m: "M5 10.300V6.700M5 8c.200-.8.7-1.300 1.450-1.300.8 0 1.300.5 1.300 1.400v2.200M7.750 8c.200-.8.7-1.300 1.450-1.300.850 0 1.350.5 1.350 1.400v2.200",
  f: "M9.700 5.400c-1.200-.4-2 .2-2 1.400v4M6.300 7.700h3",
  c: "M9.600 6.800a2.100 2.100 0 1 0 0 2.400",
  p: "M6.400 11.600V6.600M6.400 8.400a1.800 1.800 0 1 0 3.600 0 1.800 1.800 0 1 0-3.600 0z",
  v: "M6 6.300 8 10.300l2-4",
  slash: "m6.500 11 3-6",
  S: "M9.700 6.300c-.2-.700-.8-1.100-1.700-1.100-1 0-1.700.500-1.700 1.300 0 1.900 3.500.9 3.500 2.900 0 .900-.8 1.400-1.800 1.400s-1.700-.400-2-1.200",
};
const type = (tone: Tone, d: string) => toned(tone, plane(tile), bold(d));
const member = (tone: Tone, d: string) => toned(tone, plane(disc), bold(d));
/** A class with something special about it, which stands at its foot. */
const special = (mark: Shape) => toned("blue", plane(cut), bold("M9.100 5.200A2.700 2.700 0 1 0 9.100 8.800"), mark);
export const ClassNode = type("blue", letter.C);
export const AbstractClassNode = toned("blue", dashed(box(2, 2, 12, 12, 3.500)), bold(letter.C));
export const InterfaceNode = type("green", letter.I);
export const EnumNode = type("orange", letter.E);
export const RecordNode = type("purple", letter.R);
export const AnnotationNode = type("yellow", letter.at);
export const MethodNode = member("pink", letter.m);
export const FieldNode = member("orange", letter.f);
export const ConstantNode = member("yellow", letter.c);
export const VariableNode = member("teal", letter.v);
export const ParameterNode = member("purple", letter.p);
export const StaticNode = member("yellow", letter.S);
export const FunctionNode = member("pink", letter.f);
export const EndpointNode = member("teal", letter.slash);
export const BeanNode = toned("green", plane(disc), full("M10.700 5.200c.4 3.100-.7 5.300-3.100 5.300a2.200 2.200 0 0 1-2.300-2.200c0-2.500 2.800-2 5.400-3.100z"));
export const ExceptionNode = toned("red", plane(tile), full("M8.800 3.900c.3-.4.9-.2.8.300l-.4 2.600h1.500c.5 0 .8.6.5 1l-3.700 4.500c-.3.400-1 .1-.9-.400l.4-2.800H5.400c-.5 0-.8-.5-.5-.9z"));
export const TestNode = special(bold("m10.400 12.300 1.500 1.500 2.700-3.100", "green"));
export const MainNode = special(full("M10.600 10.200a.9.900 0 0 1 1.350-.780l3.500 2.050a.9.900 0 0 1 0 1.550l-3.500 2.050a.9.900 0 0 1-1.350-.780z", "green"));
export const PropertyNode = toned("teal", ...keyShape);
export const SnippetNode = toned("grey", line("M5 4.500 2 8l3 3.500M11 4.500 14 8l-3 3.500M9 4l-2 8"));
export const ValueNode = toned("grey", line("M4.500 6h7M4.500 10h7"));
export const ConditionNode = toned("teal", line("M5 5.500h6M5 8h6M5 10.500h6"));
/** Who may use a declaration, beside its own sign. */
export const PublicMark = toned("green", full(box(3.800, 7.200, 8.400, 6.300, 1.900)), line("M5.500 7.200V5.700a2.500 2.500 0 0 1 4.700-1.200"));
export const PrivateMark = toned("red", full(box(3.800, 7.200, 8.400, 6.300, 1.900)), line("M5.500 7.200V5.500a2.500 2.500 0 0 1 5 0v1.700"));
export const ProtectedMark = toned("yellow", soft(ring(5.600, 10.400, 2.300)), line("m7.300 8.700 5-5M10.300 5.700l1.600 1.600"));
export const PackageMark = toned("grey", line(ring(8, 8, 3)));
/** A method that stands in for another, and one that others stand in for. */
export const OverridesMark = toned("red", plane(disc), bold("M8 11V5.400M5.600 7.600 8 5.200l2.400 2.400"));
export const OverriddenMark = toned("blue", plane(disc), bold("M8 5v5.600M5.600 8.400 8 10.800l2.400-2.400"));
export const ImplementsMark = toned("green", plane(disc), bold("M8 11V5.400M5.600 7.600 8 5.200l2.400 2.400"));
export const ImplementedMark = toned("green", plane(disc), bold("M8 5v5.600M5.600 8.400 8 10.800l2.400-2.400"));

// ---- tool windows ------------------------------------------------------------------

export const ProjectTool = tool(plane(box(2, 6.600, 16, 10.400, 2.700)), full("M2 8.300V5.700a2.400 2.400 0 0 1 2.400-2.400h2.700c.7 0 1.300.3 1.750.8l.7.8c.3.300.6.500 1 .5h5.050A2.400 2.400 0 0 1 18 7.800v.5a2.700 2.700 0 0 0-2.700-1.700H4.700A2.700 2.700 0 0 0 2 8.300z"));
export const CommitTool = tool(plane(ring(10, 10, 5.600)), full(ring(10, 10, 2.400)), line("M1.700 10h1.900M16.400 10h1.900"));
export const StructureTool = tool(full(box(2, 2.500, 7.400, 5, 1.800)), plane(box(10.600, 7.500, 7.400, 4.500, 1.700)), plane(box(10.600, 13.500, 7.400, 4.500, 1.700)), line("M4.900 8.400v5.350a2 2 0 0 0 2 2h2.300M4.900 9.750h4.300"));
export const BookmarkTool = tool(plane("M6.400 2.300h7.200a2.300 2.300 0 0 1 2.300 2.300v11.900a1.100 1.100 0 0 1-1.750.900L10 14.400l-4.150 3a1.100 1.100 0 0 1-1.750-.900V4.600a2.300 2.300 0 0 1 2.300-2.300z"), line("M7.700 6.500h4.600"));
export const FindTool = tool(plane(ring(8.900, 8.900, 5.900)), line(ring(8.900, 8.900, 5.900)), solid("m13.700 13.300 3.500 3.500-.4.4-3.500-3.500z"));
export const RunTool = tool(plane("M4.900 4.700a2.100 2.100 0 0 1 3.200-1.800l8.700 5.350a2.100 2.100 0 0 1 0 3.600L8.100 17.200a2.100 2.100 0 0 1-3.200-1.800z"), full("M4.900 10V4.700a2.100 2.100 0 0 1 3.200-1.800l8.700 5.350c.650.4 1 1.050 1 1.750z"));
export const DebugTool = tool(plane("M4.700 10.900a4 4 0 0 1 4-4h2.600a4 4 0 0 1 4 4v1.900a5.300 5.300 0 0 1-10.600 0z"), full("M6.400 7.300a3.600 3.600 0 0 1 7.200 0 5 5 0 0 0-2.300-.5H8.700a5 5 0 0 0-2.300.500z"), line("M10 10.800v6.400M4.300 11.800H1.900M18.100 11.800h-2.400M5 15.200l-2.300 1.600M15 15.200l2.300 1.600M5.200 8.700 3.200 6.800M14.800 8.700l2-1.900"));
export const ProblemsTool = tool(plane("M7.900 3.500a2.450 2.450 0 0 1 4.200 0l5.900 10.100a2.450 2.450 0 0 1-2.100 3.700H4.100A2.450 2.450 0 0 1 2 13.600z"), solid("M9.800 7.400h.4v3.700h-.4z"), full(ring(10, 14, 1.150)));
export const TerminalTool = tool(plane(box(1.900, 3, 16.200, 14, 3.700)), bold("M5.700 7.500 8.400 10l-2.700 2.500M10.700 12.700h3.700"));
export const GitTool = tool(line("M5.700 6.500v7M14.300 8.600c0 4.100-7 2.200-8.500 4.900"), full(ring(5.700, 4.500, 2.500)), full(ring(14.300, 6.400, 2.500)), plane(ring(5.700, 15.500, 2.600)), full(ring(5.700, 15.500, 1.050)));
export const MavenTool = tool(plane(box(1.900, 1.900, 16.200, 16.200, 4.800)), bold("M5.600 13.500V7.200M5.600 9.500c.3-1.500 1.100-2.350 2.300-2.350 1.350 0 2.100.850 2.100 2.250v4.100M10 9.500c.3-1.500 1.100-2.350 2.300-2.350 1.350 0 2.100.850 2.100 2.250v4.100"));
export const GradleTool = tool(plane(box(1.900, 1.900, 16.200, 16.200, 4.800)), bold("M13.500 7.200A4.450 4.450 0 1 0 14.400 10.500h-3.700"));
export const DatabaseTool = tool(plane("M2.900 5.700h14.200v8.800c0 1.950-3.200 3.500-7.100 3.500s-7.100-1.550-7.100-3.500z"), full("M2.900 5.500C2.900 3.550 6.100 2 10 2s7.100 1.550 7.100 3.500S13.900 9 10 9 2.900 7.450 2.900 5.500z"), line("M3.300 11.500c.7 1.450 3.400 2.500 6.700 2.500s6-1.050 6.700-2.500"));
export const GraphTool = tool(full(box(6.200, 1.900, 7.600, 5.300, 1.800)), plane(box(1.400, 12.800, 7.600, 5.300, 1.800)), plane(box(11, 12.800, 7.600, 5.300, 1.800)), line("M10 8v2M5.200 12.100v-.5A1.600 1.600 0 0 1 6.800 10h6.400a1.600 1.600 0 0 1 1.600 1.600v.5"));
export const EndpointsTool = tool(plane(ring(10, 10, 8.100)), line("M2.500 10h15M10 2.500c2.300 2.100 3.500 4.600 3.500 7.500s-1.200 5.400-3.500 7.500C7.700 15.400 6.500 12.900 6.500 10S7.700 4.600 10 2.500z"));
export const HttpTool = tool(plane("M17.300 2.700 3 8.100c-1 .4-1 1.800 0 2.150l5.400 1.950z"), full("M17.300 2.700 8.400 12.200l2.050 5.050c.4 1 1.800 1 2.150 0z"));
export const BellTool = tool(plane("M4.900 8.300a5.100 5.100 0 0 1 10.200 0c0 2.500.6 3.700 1.450 4.700.8.950.1 2.300-1.050 2.300h-11C3.350 15.300 2.650 13.950 3.450 13c.850-1 1.450-2.200 1.450-4.700z"), line("M8.200 17.200a2 2 0 0 0 3.600 0"));
export const TodoTool = tool(plane(box(1.900, 1.900, 16.200, 16.200, 4.800)), bold("m5.200 7.200 1.200 1.200 2-2.400M5.200 12.700l1.200 1.200 2-2.400M11.300 7.400h3.500M11.300 12.900h3.500"));
export const ServicesTool = tool(plane("M8.700 2.200a2.600 2.600 0 0 1 2.600 0l4.900 2.850A2.600 2.600 0 0 1 17.500 7.300v5.400a2.600 2.600 0 0 1-1.300 2.250l-4.900 2.850a2.600 2.600 0 0 1-2.600 0l-4.900-2.850A2.600 2.600 0 0 1 2.500 12.700V7.300a2.600 2.600 0 0 1 1.300-2.250z"), full("M7.900 7.500a1 1 0 0 1 1.500-.850l4.100 2.450a1 1 0 0 1 0 1.750l-4.100 2.450a1 1 0 0 1-1.500-.850z"));
export const PluginsTool = tool(plane(box(2, 2, 7.200, 7.200, 2.200)), plane(box(2, 10.800, 7.200, 7.200, 2.200)), plane(box(10.800, 10.800, 7.200, 7.200, 2.200)), full("M13.250 1.700a1.600 1.600 0 0 1 2.300 0l2.750 2.750a1.600 1.600 0 0 1 0 2.300L15.550 9.500a1.600 1.600 0 0 1-2.300 0L10.500 6.750a1.600 1.600 0 0 1 0-2.300z"));
export const HierarchyTool = tool(full(ring(10, 4.400, 2.700)), plane(ring(4.500, 15.300, 2.800)), plane(ring(15.500, 15.300, 2.800)), line("M10 7.900V10M4.500 11.700A1.700 1.700 0 0 1 6.200 10h7.600a1.700 1.700 0 0 1 1.700 1.700"));
export const GearTool = tool(line(`M8.700 2.800h2.600l.45 2 1.300.75 1.950-.620 1.300 2.260-1.500 1.380v1.500l1.500 1.380-1.300 2.260-1.950-.620-1.300.75-.45 2H8.700l-.45-2-1.300-.75-1.950.620-1.300-2.260 1.500-1.380v-1.500L3.700 7.190 5 4.930l1.950.620 1.300-.75z${ring(10, 9.300, 2.200)}`));
