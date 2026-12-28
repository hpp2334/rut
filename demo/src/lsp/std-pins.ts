/**
 * The playground's LSP-analysis-only std pin table — these source zips
 * feed the LSP dep walk (the virtual `$RUT_HOME` store behind the
 * deps panel), never `RutEngine`. Runnable programs use the fixed
 * provider-bearing package zips embedded in `crates/rut-wasm/build.rs`
 * (`ink`, `http`, `flow`, `json`); optional extra packages mount through
 * `mount_package` with locally built provider-bearing zips. The shas
 * verify every LSP fetch, so a drifted CDN answer refuses the dep, never
 * mounts quiet bytes.
 */

/** the std cut whose source zips the LSP fetch pins (published by the human act) */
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

/** the five std source pkgs, in lock order (sorted by url; the demo omits `sse`) */
export const STD_PINS: StdPin[] = [
  { name: "flow", url: stdZipUrl("flow"), sha256: "7fd2d47421e17df567606ca816b9352495fed28571277d359771c84416aba587" },
  { name: "http", url: stdZipUrl("http"), sha256: "75684cdeba176cd9a3cea9c5e46839a51e5300a5abf9de04ece3873b6d2a59ff" },
  { name: "ink", url: stdZipUrl("ink"), sha256: "a62a6b6d6adbecfcfef5149480391549a5b0e34a7d2606125bd09067e1ac3796" },
  { name: "json", url: stdZipUrl("json"), sha256: "c8d6a88dce38003d9de590366313068fa1b35ea3a21ad7dd50318b7394fc7eb7" },
];
