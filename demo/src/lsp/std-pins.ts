/**
 * The playground's std pin table — the SAME pins `rut new` scaffolds
 * (the std-v22 re-cut's `crates/rut-cli/template/rut.lock`),
 * baked here because the browser never reads the repo: the shas are
 * the committed `dist/std/*.zip` bytes the lock vouches, and the urls
 * pin the LANDED COMMIT that carries them on jsDelivr's gh lane (an
 * immutable sha ref serves before `publish-std` cuts the tag —
 * stricter than the tag once it exists, and the bytes are identical).
 *
 * A std re-cut (the next `pack-std` + template re-pin) moves this
 * table with it: the shas here must stay the lock's, and the sha ref
 * must name a commit whose `dist/std/` mirror carries exactly those
 * bytes (the boot lane verifies — a drifted fetch refuses the dep,
 * never mounts quiet bytes).
 */

/** the landed commit whose `dist/std/` mirror the fetches pin */
export const PIN_SHA = "650f5b68b258dac5427eb79d069e02aead9e86b3";

/** the jsDelivr gh-lane url one std zip serves at (the sha-pinned ref) */
export function stdZipUrl(name: string): string {
  return `https://cdn.jsdelivr.net/gh/hpp2334/rut@${PIN_SHA}/dist/std/${name}.zip`;
}

/** one std row: the manifest/lock name, the pinned url, the zip's sha256 */
export interface StdPin {
  name: string;
  url: string;
  sha256: string;
}

/** the nine std source pkgs, in lock order (sorted by url) */
export const STD_PINS: StdPin[] = [
  { name: "calc", url: stdZipUrl("calc"), sha256: "af9725c26ddcb0f0437f9387c552fbbcbcb130cf1bc7d13d2d4b32dcc68838b3" },
  { name: "flow", url: stdZipUrl("flow"), sha256: "4c7e99f5fbec0f787049fb0067e1252ac98a1ae426a7d741ec16adf0ec68f8e7" },
  { name: "futures", url: stdZipUrl("futures"), sha256: "5f74efeac2d81a08e434a580d79e71e468d519b783c3b06c5c722f9e2fd73bc4" },
  { name: "http", url: stdZipUrl("http"), sha256: "c86593a6e69b0dc6cd900f75cd1056b2f7a0c2bb4a82d08643a9b41905a875ea" },
  { name: "ink", url: stdZipUrl("ink"), sha256: "359a93a2e32f2ef09ae710b81b57ba0a691b588971dcf7110301b39a9ffba11e" },
  { name: "json", url: stdZipUrl("json"), sha256: "3cbf295170c0a8723654ac8774417bc55863522525aa615147140273392b0033" },
  { name: "nmapset", url: stdZipUrl("nmapset"), sha256: "b9c7b81e520e7d2f39e60dfd64fe303669ddc870e18dae55609aa635cf373472" },
  { name: "pouch", url: stdZipUrl("pouch"), sha256: "bd823a4903c93f72ac48723f5249fd5592590ffffdd15faf9da6de4821bd510a" },
  { name: "strbuild", url: stdZipUrl("strbuild"), sha256: "b1000f1752fd24970c9bb0e519a45fbf7184d98a54318c0a19edccae4a4c273c" },
];
