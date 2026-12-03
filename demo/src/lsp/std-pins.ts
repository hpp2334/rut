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
  { name: "flow", url: stdZipUrl("flow"), sha256: "29883d23ef71d902eacf778270e83d1be37e5c8c6a4b3976eab041009dd0eabe" },
  { name: "futures", url: stdZipUrl("futures"), sha256: "cff03c1b0de1f07be2a0cbc9ff7de2231befac9819b2aa719207e1a95a866d12" },
  { name: "http", url: stdZipUrl("http"), sha256: "9ee4405ad6feef5dee143577fe0e585922532fd1de1b063e7dc05e6dc7b19209" },
  { name: "ink", url: stdZipUrl("ink"), sha256: "d7e53aec5e2f855a4ef213cca1c2583086a1e457884a0b0900beeabd59db800b" },
  { name: "json", url: stdZipUrl("json"), sha256: "2ed0cf5a65a3eeb9d8892d7415243e5fef175d0a3ca12d8e78093167e4eb2f54" },
  { name: "nmapset", url: stdZipUrl("nmapset"), sha256: "0195fde4a991c339ae0e10ca45fb9829abd6dedea5e1a695f32e0e87b3820725" },
  { name: "pouch", url: stdZipUrl("pouch"), sha256: "b21da8ee006af970c5deadea02518a48d8c5453a5bad24e610480b2fa1fc5009" },
  { name: "strbuild", url: stdZipUrl("strbuild"), sha256: "11eddd8dffe25092fef98a0ade6ec1efd76c9c0f88274dc64c440ea4221a7add" },
];
