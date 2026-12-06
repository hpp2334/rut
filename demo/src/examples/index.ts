/**
 * The classics: real, runnable rut programs — the exact files the
 * repo's native gate compiles and runs (`crates/rut-cli/tests/
 * playground.rs`), read raw so the playground edits live sources,
 * not string copies.
 *
 * Order here is the playground order: algorithms first (the classics),
 * then the language-surface tours, then the memory shapes.
 */

import type { RutCase } from "../cases";

import sieveSrc from "./sieve/src/mod.rut";
import quicksortSrc from "./quicksort/src/mod.rut";
import matrixMulSrc from "./matrix-mul/src/mod.rut";
import structsSrc from "./structs/src/mod.rut";
import closuresGenericsSrc from "./closures-generics/src/mod.rut";
import recordsSrc from "./records/src/mod.rut";
import literalsSrc from "./literals/src/mod.rut";
import checkedArithSrc from "./checked-arith/src/mod.rut";
import strViewsSrc from "./str-views/src/mod.rut";
import bytesSrc from "./bytes/src/mod.rut";
import opaqueSrc from "./opaque/src/mod.rut";
import whenSrc from "./when/src/mod.rut";
import ifExprSrc from "./if-expr/src/mod.rut";
import mapsSrc from "./maps/src/mod.rut";
import nodeCycleSrc from "./node-cycle/src/mod.rut";
import treeSrc from "./tree/src/mod.rut";
import weakCacheSrc from "./weak-cache/src/mod.rut";
import typeAliasesSrc from "./type-aliases/src/mod.rut";

export const EXAMPLES: RutCase[] = [
  {
    id: "ex-sieve",
    name: "sieve",
    blurb: "Sieve of Eratosthenes — flat [u8]/[i32] primitive buffers",
    source: sieveSrc,
  },
  {
    id: "ex-quicksort",
    name: "quicksort",
    blurb: "in-place [i32] mutation (handles, shared with the caller), recursion",
    source: quicksortSrc,
  },
  {
    id: "ex-matrix-mul",
    name: "matrix multiply",
    blurb: "flat [f32] hot loops — unboxed buffers, no per-element refcounts",
    source: matrixMulSrc,
  },
  {
    id: "ex-structs",
    name: "structs",
    blurb: "struct-method construction (new/from), Self {}, member pub + sealing",
    source: structsSrc,
  },
  {
    id: "ex-closures-generics",
    name: "closures & generics",
    blurb: "anonymous fns (block bodies — no arrow form), monomorphized generics, fn types, capture",
    source: closuresGenericsSrc,
  },
  {
    id: "ex-records",
    name: "records",
    blurb: "reference semantics (sharing by default), field-wise compare — `==` on records is a compile error",
    source: recordsSrc,
  },
  {
    id: "ex-literals",
    name: "literals",
    blurb: "numeric suffixes, plain/raw/format strings, fixed [T], bytes buffers",
    source: literalsSrc,
  },
  {
    id: "ex-checked-arith",
    name: "checked arithmetic",
    blurb: "wrapping_* wraps two's-complement, checked_* answers the (T, bool) tuple",
    source: checkedArithSrc,
  },
  {
    id: "ex-str-views",
    name: "str views",
    blurb: "O(1) slice views (a slice IS a str), codepoints — s.code / str::from_code",
    source: strViewsSrc,
  },
  {
    id: "ex-bytes",
    name: "bytes",
    blurb: "the binary primitive — encode/decode, clone as the ONE copy",
    source: bytesSrc,
  },
  {
    id: "ex-opaque",
    name: "opaque",
    blurb: "opaque / opaque::downcast<T> -> ?T / is — erasure and checked recovery",
    source: opaqueSrc,
  },
  {
    id: "ex-when",
    name: "when",
    blurb: "when pattern expressions over enums, exhaustiveness",
    source: whenSrc,
  },
  {
    id: "ex-if-expr",
    name: "if expressions",
    blurb: "the if ATOM — if (cond) { x } else { y } as an expression — and block tails (implicit return)",
    source: ifExprSrc,
  },
  {
    id: "ex-maps",
    name: "maps & sets",
    blurb: "the primitive map<K, V> lane — literals, indexing, compound assignment, pair iteration; a set is map<K, nil>",
    source: mapsSrc,
  },
  {
    id: "ex-node-cycle",
    name: "node cycle",
    blurb: "strong cycles keep cells alive — the program's responsibility; no collector (a weak edge is `Weak<T>`)",
    source: nodeCycleSrc,
  },
  {
    id: "ex-tree",
    name: "tree",
    blurb: "recursive structs (?Node nullable fields), composite fields as handle slots",
    source: treeSrc,
  },
  {
    id: "ex-weak-cache",
    name: "weak cache",
    blurb: "the cache/observer shape, shown with strong refs (`Weak<T>` is the weak edge)",
    source: weakCacheSrc,
  },
  {
    id: "ex-type-aliases",
    name: "type aliases",
    blurb: "transparent aliases, bound-only unions, inline `requires` at the call site",
    source: typeAliasesSrc,
  },
];
