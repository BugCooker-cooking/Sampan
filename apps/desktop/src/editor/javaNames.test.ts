import { EditorState } from "@codemirror/state";
import { describe, expect, it } from "vitest";
import { java, javaNames } from "./javaNames";

const looks = (code: string) => {
  const state = EditorState.create({ doc: code, extensions: java() });
  return javaNames(state, 0, code.length).map(({ from, to, look }) => `${code.slice(from, to)}:${look}`);
};

describe("the names in Java code", () => {
  it("tells what a file declares", () => {
    expect(looks("class Order<T> { private long id; static final int MAX_SIZE = 3; Order(long id) {} T total(int rate) { int sum; } }"))
      .toEqual(["Order:type", "T:type", "id:field", "MAX_SIZE:constant", "Order:method", "total:method"]);
    expect(looks("record Item(String name) { Item { } } enum State { NEW, PAID } @interface Id { String value(); }"))
      .toEqual(["record:keyword", "Item:type", "name:field", "Item:method", "State:type", "NEW:constant", "PAID:constant", "Id:type", "value:method"]);
  });

  it("tells classes, fields and constants in code", () => {
    expect(looks("class A { void a() { this.state = State.PAID; order.total = MAX_SIZE; List.of().map(Item::price); Outer.Inner.make(); } }").slice(2))
      .toEqual(["state:field", "State:type", "PAID:constant", "total:field", "MAX_SIZE:constant", "List:type", "price:method", "Outer:type", "Inner:type"]);
  });

  it("leaves alone what may be one thing or the other", () => {
    expect(looks("class A { void a(int x) { URL.of(x); x++; CACHE_KEYS.get(x); T.b(); } }").slice(2)).toEqual(["CACHE_KEYS:constant"]);
  });

  it("knows the class of an import, but not what else is imported from it", () => {
    expect(looks("package shop.core;\nimport java.util.List;\nimport java.util.*;\nimport static java.util.List.of;\nimport static java.util.Map.*;"))
      .toEqual(["List:type", "List:type", "Map:type"]);
  });

  it("knows the keywords that are names elsewhere", () => {
    expect(looks("sealed interface Shape permits Dot {} record Dot(int record) implements Shape {}"))
      .toEqual(["sealed:keyword", "Shape:type", "permits:keyword", "record:keyword", "Dot:type", "record:field"]);
  });

  it("tells documentation from other comments", () => {
    expect(looks("/** Said. */ /* Not said. */ /**/ class A { }")).toEqual(["/** Said. */:doc", "A:type"]);
  });
});
