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
  { name: "calc", url: stdZipUrl("calc"), sha256: "4eb5956847f0938dca82e7c0cf6ea0148b5f7c4246b834111bdeb6c6088870f4" },
  { name: "flow", url: stdZipUrl("flow"), sha256: "57b748d5fae8baac21722aeb1559d9dcb7e595ee913c533f83e9519e3834bf2d" },
  { name: "futures", url: stdZipUrl("futures"), sha256: "cff03c1b0de1f07be2a0cbc9ff7de2231befac9819b2aa719207e1a95a866d12" },
  { name: "http", url: stdZipUrl("http"), sha256: "9ee4405ad6feef5dee143577fe0e585922532fd1de1b063e7dc05e6dc7b19209" },
  { name: "ink", url: stdZipUrl("ink"), sha256: "d7e53aec5e2f855a4ef213cca1c2583086a1e457884a0b0900beeabd59db800b" },
  { name: "json", url: stdZipUrl("json"), sha256: "873cb3f59e9f8ad0d7308476e57ca7228cbb64f29e5cbf438a929a6b21bec51f" },
  { name: "nmapset", url: stdZipUrl("nmapset"), sha256: "0195fde4a991c339ae0e10ca45fb9829abd6dedea5e1a695f32e0e87b3820725" },
  { name: "pouch", url: stdZipUrl("pouch"), sha256: "2c305ef7377b2270c42602fdc55352de7c9e2214c459c70e61a52d2defb8bffb" },
  { name: "strbuild", url: stdZipUrl("strbuild"), sha256: "11eddd8dffe25092fef98a0ade6ec1efd76c9c0f88274dc64c440ea4221a7add" },
];
