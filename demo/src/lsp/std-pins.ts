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
 * A package release publishes its version through the GitHub Release
 * workflow (`rut publish`, `.github/workflows/publish-package.yml`);
 * this committed `std-v26` pin table stays the playground snapshot.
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

/** the six std source pkgs, in lock order (sorted by url; the demo omits `sse`) */
export const STD_PINS: StdPin[] = [
  { name: "flow", url: stdZipUrl("flow"), sha256: "7fd2d47421e17df567606ca816b9352495fed28571277d359771c84416aba587" },
  { name: "futures", url: stdZipUrl("futures"), sha256: "fcaebf6ac411ff70810db41da2c84f9bd148092299f2f88312e1a8d15479739d" },
  { name: "http", url: stdZipUrl("http"), sha256: "75684cdeba176cd9a3cea9c5e46839a51e5300a5abf9de04ece3873b6d2a59ff" },
  { name: "ink", url: stdZipUrl("ink"), sha256: "a62a6b6d6adbecfcfef5149480391549a5b0e34a7d2606125bd09067e1ac3796" },
  { name: "json", url: stdZipUrl("json"), sha256: "c8d6a88dce38003d9de590366313068fa1b35ea3a21ad7dd50318b7394fc7eb7" },
  { name: "strbuild", url: stdZipUrl("strbuild"), sha256: "24915c87c2117a554bb796894f6aacfb5025932fe402a11e07530afca141c0a5" },
];
