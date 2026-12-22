import type { ClassMembers } from "./bindings/ClassMembers";
import type { Generated } from "./bindings/Generated";

/** A field or method that can be chosen. */
interface Option {
  id: string;
  name: string;
  type: string;
  /** The type the method comes from. */
  group: string | null;
  tags: string[];
  on: boolean;
}

/** What makes sense to choose for a kind of code, and what is chosen at first. */
export function optionsFor(what: Generated, { fields, methods }: ClassMembers): Option[] {
  if (what === "override" || what === "implement") {
    return methods
      .filter((method) => what === "override" || method.isAbstract)
      .map((method) => ({ id: method.id, name: method.signature, type: method.type, group: method.owner, tags: method.isAbstract && what === "override" ? ["abstract"] : [], on: what === "implement" }));
  }
  const wanted = fields.filter((field) => {
    switch (what) {
      case "constructor":
        return !field.isStatic && !(field.isFinal && field.hasValue);
      case "getters":
        return !field.hasGetter;
      case "setters":
        return !field.isFinal && !field.hasSetter;
      case "accessors":
        return !field.hasGetter || (!field.isFinal && !field.hasSetter);
      default:
        return !field.isStatic;
    }
  });
  return wanted.map((field) => ({
    id: field.name,
    name: field.name,
    type: field.type,
    group: null,
    tags: [...(field.isStatic ? ["static"] : []), ...(field.isFinal ? ["final"] : [])],
    on: !field.isStatic,
  }));
}
