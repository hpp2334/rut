/**
 * The playground's std pin table — the SAME pins `rut new` scaffolds
 * (`crates/rut-cli/template/rut.lock`), baked here because the browser
 * never reads the repo: the shas are the committed `dist/std/*.zip` bytes
 * the lock vouches, and the urls pin the PUBLISHED `std-v26` tag on
 * jsDelivr's gh lane (publishing ADVANCES, never rewrites — an existing
 * tag is refused — so the tag names committed bytes immutably; the sha
 * values still verify every fetch, so a drifted CDN answers refuses the
 * dep, never mounts quiet bytes).
 *
 * A std re-cut (`pack-std` → review → `publish-std`) moves this table
 * with it: `PIN_TAG` and the shas here must stay the lock's.
 */

/** the published std tag whose source zips the fetches pin */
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

/** the nine std source pkgs, in lock order (sorted by url) */
export const STD_PINS: StdPin[] = [
  { name: "calc", url: stdZipUrl("calc"), sha256: "917c135aec8a1defa4a0b2b15627f519fcfd36e732ad30a90a4b47c5c67aeb89" },
  { name: "flow", url: stdZipUrl("flow"), sha256: "0a7cbe13bae83c9b8b32f8d2c6760bd4f552bdef728efae6bc92115a3abf1f97" },
  { name: "futures", url: stdZipUrl("futures"), sha256: "5f74efeac2d81a08e434a580d79e71e468d519b783c3b06c5c722f9e2fd73bc4" },
  { name: "http", url: stdZipUrl("http"), sha256: "c86593a6e69b0dc6cd900f75cd1056b2f7a0c2bb4a82d08643a9b41905a875ea" },
  { name: "ink", url: stdZipUrl("ink"), sha256: "359a93a2e32f2ef09ae710b81b57ba0a691b588971dcf7110301b39a9ffba11e" },
  { name: "json", url: stdZipUrl("json"), sha256: "0d53b91515d0945233ad7c9ff1ac6cfbe636d02f6588b7d20d2ae4f2f5819406" },
  { name: "nmapset", url: stdZipUrl("nmapset"), sha256: "b9c7b81e520e7d2f39e60dfd64fe303669ddc870e18dae55609aa635cf373472" },
  { name: "pouch", url: stdZipUrl("pouch"), sha256: "90eb366507e4a7eeca2d644a89977c8007c121d7700b64cfeb18a09833c9835c" },
  { name: "strbuild", url: stdZipUrl("strbuild"), sha256: "b1000f1752fd24970c9bb0e519a45fbf7184d98a54318c0a19edccae4a4c273c" },
];
