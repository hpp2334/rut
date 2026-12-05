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
  { name: "calc", url: stdZipUrl("calc"), sha256: "702006a3b7a7f7300d2a6dcf4200594857a61da7c7455a0a0b682f35e048f39d" },
  { name: "flow", url: stdZipUrl("flow"), sha256: "785025e1d2ec7f8111c7e7bbb6f83ea1c51ed304cd8ee3be681a3b2486dcff29" },
  { name: "futures", url: stdZipUrl("futures"), sha256: "735d19bdbcda56c0170e402386d7f7089129f115fb5de7c5f477c5b76519ea5b" },
  { name: "http", url: stdZipUrl("http"), sha256: "afa548909ea11bb5e904178dabbe7955dedd15ffc46f12db95e0dcb5ca15748a" },
  { name: "ink", url: stdZipUrl("ink"), sha256: "e061d91fd5e3038cb9c882247268e8fc0de2bdfbd914c39cf058769999cb2887" },
  { name: "json", url: stdZipUrl("json"), sha256: "6c75337597e677953929476a9689cc20057b507aa3d29022457db0342120a22f" },
  { name: "strbuild", url: stdZipUrl("strbuild"), sha256: "12cdce62b99386d05013f922010a0f16c34657c771aa5f099001a002befe73e8" },
];
