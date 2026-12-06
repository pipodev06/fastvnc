import { describe, expect, it } from "vitest";
import { unirRuta } from "./ModalExplorador";

describe("unirRuta", () => {
  it("usa el separador del equipo remoto", () => {
    expect(unirRuta("C:\\", "a.txt")).toBe("C:\\a.txt");
    expect(unirRuta("C:\\Users\\ana", "a.txt")).toBe("C:\\Users\\ana\\a.txt");
    expect(unirRuta("/", "etc")).toBe("/etc");
    expect(unirRuta("/home/ana", "a.txt")).toBe("/home/ana/a.txt");
  });
});
