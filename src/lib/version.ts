/** Format the UI display string containing SemVer version and unique build ID. */
export function formatAppVersionLabel(
  version = typeof __APP_VERSION__ !== "undefined" ? __APP_VERSION__ : "0.0.0",
  buildId = typeof __APP_BUILD_ID__ !== "undefined" ? __APP_BUILD_ID__ : "",
): string {
  const cleanVersion = String(version || "0.0.0").trim();
  const cleanBuildId = String(buildId || "").trim();
  return cleanBuildId
    ? `version ${cleanVersion} build (${cleanBuildId})`
    : `version ${cleanVersion}`;
}
