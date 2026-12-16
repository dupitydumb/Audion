import { describe, it, expect } from "vitest";
import { formatAppVersionLabel } from "./version";

describe("formatAppVersionLabel", () => {
  it("formats version and random build id in the requested layout", () => {
    expect(formatAppVersionLabel("1.6.2", "a3f9c12d")).toBe(
      "version 1.6.2 build (a3f9c12d)",
    );
  });

  it("omits build suffix cleanly when buildId is empty", () => {
    expect(formatAppVersionLabel("1.6.2", "   ")).toBe("version 1.6.2");
  });

  it("keeps injected Vite __APP_VERSION__ clean SemVer and __APP_BUILD_ID__ 8-char hex", () => {
    expect(__APP_VERSION__).toMatch(/^\d+\.\d+\.\d+/);
    expect(__APP_VERSION__).not.toContain("build");
    expect(__APP_BUILD_ID__).toMatch(/^[0-9a-f]{8}$/i);
    expect(formatAppVersionLabel()).toBe(
      `version ${__APP_VERSION__} build (${__APP_BUILD_ID__})`,
    );
  });
});
