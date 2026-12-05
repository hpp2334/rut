/**
 * The playground's std pin table — the same pins `rut new` scaffolds
 * (`crates/rut-cli/template/rut.lock`) MINUS `sse`, baked here because
 * the browser never reads the repo: the shas are the committed
 * `dist/std/*.zip` bytes the lock vouches, and the urls pin the
 * PUBLISHED `std-v26` tag on jsDelivr's gh lane (publishing ADVANCES,
 * never rewrites — an existing tag is refused — so the tag names
 * committed bytes immutably; the sha values still verify every fetch,
 * so a drifted CDN answer refuses the dep, never mounts quiet bytes).
 *
 * A std re-cut (`pack-std` → review → `publish-std`) moves this table
 * with it: `PIN_TAG` and the shas here must stay the lock's.
 */

/** the std cut whose source zips the fetches pin (published by the human act) */
export const PIN_TAG = "std-v26";

/** the jsDelivr gh-lane url one std zip serves at (the published tag) */
export function stdZipUrl(name: string): string {
  return `https://cdn.jsdelivr.net/gh/hpp2334/rut@${PIN_TAG}/dist/std/${name}.zip`;
}

/** one std row: the manifest/lock name, the pinned url, the zip's sha256 */
export interface StdPin {
  name: string;
  url: string;
  sha256: string;
}

/** the seven std source pkgs, in lock order (sorted by url; the demo omits `sse`) */
export const STD_PINS: StdPin[] = [
  { name: "calc", url: stdZipUrl("calc"), sha256: "a1e43a7e70903e15da13c8295a780c774efe8a46b4a43a951207b36dc62b92ec" },
  { name: "flow", url: stdZipUrl("flow"), sha256: "bff466ef1093ebb9d8f3d543ff395690e523183f0fa28302cc8c2c63651c31db" },
  { name: "futures", url: stdZipUrl("futures"), sha256: "ffcbebfbb2f583d8d0d30754121a512b8bd85b5e71743daacdef1758a3885560" },
  { name: "http", url: stdZipUrl("http"), sha256: "3322132f68b8a667646d353479f317559122a1d6136c2b170eb58f0b77dd43af" },
  { name: "ink", url: stdZipUrl("ink"), sha256: "3131229ce4c699932297236e010f24b4842b690237d3fcf0e36b0ad217652ac3" },
  { name: "json", url: stdZipUrl("json"), sha256: "9f8253bdabd734888af7149c7ea8e224f88994def651237f26fa2eea183b6b8d" },
  { name: "strbuild", url: stdZipUrl("strbuild"), sha256: "5c2da5eb383dfade944fdf54bebe432f09a94ca5ea833cf37b3ea008b66fb562" },
];
