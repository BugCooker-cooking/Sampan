import { expect, it } from "vitest";
import { newJavaFile, packageOf } from "./newFile";

it("derives the package from the folder", () => {
  expect(packageOf("/p/app/src/main/java/com/acme/shop")).toBe("com.acme.shop");
  expect(packageOf("C:\\p\\src\\test\\java\\com\\acme")).toBe("com.acme");
  expect(packageOf("/p/src/main/java")).toBe("");
  expect(packageOf("/p/src/main/resources/mapper")).toBeNull();
});

it("creates the kind of type that was asked for", () => {
  const folder = "/p/src/main/java/com/acme";
  expect(newJavaFile("Order", folder)).toEqual({ name: "Order.java", text: "package com.acme;\n\npublic class Order {\n}\n" });
  expect(newJavaFile("  interface OrderService", folder).text).toContain("public interface OrderService {");
  expect(newJavaFile("record Point", "/p/src/main/java").text).toBe("public record Point() {\n}\n");
});
