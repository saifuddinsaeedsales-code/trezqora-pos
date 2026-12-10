import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { mockInvoke } from "./mock";
import { PDF_PREVIEW_NOTE, pdfNote } from "./tv";

describe("TV06 Build PDF in the browser preview", () => {
  it("the preview has no PDF path, so it says so instead of staying silent", async () => {
    const narc = (await mockInvoke("tv_narcotics_report", { from: "", to: "" })) as { pdfPath: string; rows: unknown[] };
    const rec = (await mockInvoke("tv_recall_report", {})) as { pdfPath: string; rows: unknown[] };
    expect(narc.pdfPath).toBe(""); // the mock never fakes a PDF
    expect(rec.pdfPath).toBe("");
    expect(PDF_PREVIEW_NOTE).toBe("PDF is built in the desktop app. This preview shows the rows only.");
    expect(pdfNote(narc)).toBe(PDF_PREVIEW_NOTE);
    expect(pdfNote(rec)).toBe(PDF_PREVIEW_NOTE);
  });
  it("shows nothing extra when the desktop app returned a real file path, or before a report is built", () => {
    expect(pdfNote({ pdfPath: "C:\\Data\\Reports\\narcotics_2026-12-01_2026-12-31.pdf" })).toBe("");
    expect(pdfNote(null)).toBe("");
  });
  it("both Build PDF buttons have the note under them", () => {
    const s = readFileSync(new URL("../screens/Tv01.tsx", import.meta.url), "utf8");
    expect(s).toContain("pdfNote(narc)");
    expect(s).toContain("pdfNote(rec)");
  });
});
