import { describe, expect, it } from "vitest";
import { arrange } from "./companion";

const main = { x: 0, y: 60, width: 6016, height: 3104 };
const prev = { scale: 2, maximized: false, floating: false, frame: { x: 1648, y: 406, width: 2720, height: 1720 } };
const trim = { x: 0, y: 0, width: 0, height: 0 };
describe("desktop companion", () => {
  it("uses the work area after the menu strip and above the dock", () => {
    expect(arrange(main, trim, 2, "side", prev)).toEqual({ x:5376, y:60, width:640, height:3104 });
    expect(arrange(main, trim, 2, "wide", prev)).toEqual(main);
    expect(arrange(main, trim, 2, "local", prev)).toEqual(main);
    expect(arrange(main, trim, 2, "normal", prev)).toEqual(prev.frame);
  });
  it("does not assume the monitor starts at zero", () => {
    const area = { x:-1920, y:-240, width:1920, height:1040 };
    expect(arrange(area, trim, 1, "side", prev)).toEqual({ x:-320,y:-240,width:320,height:1040 });
    expect(arrange(area, trim, 1, "normal", prev)).toEqual({ x:-1360,y:-60,width:1360,height:860 });
  });
  it("accounts for fractional scaling and a frame around the content", () => {
    const area = { x:1760, y:0, width:1920, height:1040 };
    const border = { ...trim, width:16, height:39 };
    expect(arrange(area, border, 1.25, "side", prev)).toEqual({ x:3264,y:0,width:400,height:1001 });
    expect(arrange(area, border, 1.25, "wide", prev)).toEqual({ x:1760,y:0,width:1904,height:1001 });
  });
  it("keeps a restored frame on the current screen if the previous display disappeared", () => {
    const area = { x:0,y:0,width:1280,height:760 };
    expect(arrange(area, trim, 1, "normal", prev)).toEqual(area);
  });
  it("declines compact mode if the complete IDE would not fit", () => {
    expect(arrange({ ...main, width:1600 },trim,2,"side",prev)).toBeNull();
    expect(arrange({ ...main, height:1039 },trim,2,"wide",prev)).toBeNull();
  });
});
