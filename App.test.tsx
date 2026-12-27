// The Rust root tested from TypeScript: `nsh test` runs this file in a
// headless runner it builds with the crate, and `open(".")` starts the root
// (`nsh.json` "root").
import { expect, open, test } from "nsh/test";

test("muestra la bienvenida de Arpía", async () => {
  const app = await open(".");
  const texts = app.texts();
  expect(texts).toContain("Arpía");
  expect(texts).toContain("Tu entorno de desarrollo Linux, en la tablet");
  expect(texts).toContain("Terminal real dentro del guest Ubuntu");
  expect(texts).toContain("Ubuntu Base y nsh, preparados en la tablet");
});
