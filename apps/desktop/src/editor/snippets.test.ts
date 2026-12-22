import { expect, it } from "vitest";
import { tabStops } from "./snippets";

it("keeps multiple copies of named fields linked and empty fields independent", () => {
  expect(tabStops("${i} ${} ${i} ${} ${0}")).toBe("${1:i} ${2} ${1:i} ${3} ${0}");
});

it("keeps explicit numbering and assigns named fields before the final stop", () => {
  expect(tabStops("${0} ${name} ${1:id} ${name}")).toBe("${0} ${2:name} ${1:id} ${2:name}");
  expect(tabStops("log(title);")).toBe("log(title);${0}");
  expect(tabStops("${x} = ${};")).toBe("${x} = ${};");
});
