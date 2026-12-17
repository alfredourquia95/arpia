// The Rust root tested from TypeScript: `nsh test` runs this file in a
// headless runner it builds with the crate, and `open(".")` starts the root
// (`nsh.json` "root").
import { expect, open, test } from "nsh/test";

test("muestra la pantalla de entorno", async () => {
  const app = await open(".");
  expect(app.texts()).toContain("Arpía — entorno Linux");
  expect(app.texts()).toContain("Preparar entorno");
  expect(app.texts()).toContain("Probar contenedor");
});
