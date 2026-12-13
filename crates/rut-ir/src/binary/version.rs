/// `RUTC` — the compiler/VM value wire (and the wasm handoff), never a
/// file artifact.
pub const MAGIC: &[u8; 4] = b"RUTC";
/// v6: the primitive-optional element store (`[?prim]` arrays hold raw
/// payloads + nil tags) — array element ops bake the new
/// `OptPrim`/`OptPrimRaw`/`OptPrimLoad` repr codes; stale v5 artifacts carry
/// Ref-repr element ops the new engines must not run on raw stores, and are
/// rejected with the standard version error
/// v7: `opaque.downcast<T>(o)` yields `?T` (refval-round2) — a declared-
/// surface change (the 5→6 precedent): stale v6 artifacts carry the tuple
/// shape's `(T, bool)` lowering and are rejected with the standard version
/// error
/// v8: the StackTrace surface — the
/// the intrinsic surface: `StackTrace::capture` + the struct
/// (the member contract), a declared-surface change (the 6→7
/// precedent); the func table also serializes `pos` (pc → line/col)
/// beside `spans`, so stale v7 artifacts are rejected with the standard
/// version error
/// v8 (still): the entry-err contract (err-channel phase 3) rides 8 —
/// `entry fn` returns widened to `(?T, err)` under the ORIGINAL rule,
/// which is a CHECK relaxation, not a format change: no new op, no new
/// type encoding (`Opt` already serializes), no declared-surface change.
/// Old artifacts are bit-identical in behavior (their root ret types can
/// never mention `Opt` — the old checker rejected exactly that), and the
/// reverse direction is toolchain-guarded (an old compiler refuses the
/// source, so it can never emit such an artifact). The 6→7 and 7→8 bumps
/// were both format-affecting; this is not, and a bump would burn every
/// cached v8 artifact for zero protection.
/// v9: the orphan rule — a
/// REJECTION addition, the 5→6 precedent: a source whose `impl Trait for
/// Type` names a trait and a type both defined outside its pkg compiles
/// under 8 and is refused under 9. Codegen is invariant (the rule gates
/// which sources reach emit, never what emit produces — dispatch,
/// vtables and byte output are identical), so no decode/verify change
/// rides this: the bump is policy, not format necessity, and a v8
/// artifact remains behaviorally correct forever. It moves because the
/// version byte is the only provenance marker the wire carries
/// about the law that produced it — rejecting-more can strand a source,
/// and the byte is what says which law it was.
/// v11: the opaque-is law (opaque-is batch phase 1) — `is` on an
/// opaque box answers BY THE BOX: `o is X` misses for every payload X
/// (concrete AND trait — the IsType/IsIface op bodies read `cell.ty`),
/// `o is opaque` (or an alias) stays true, and `downcast<T>` is the
/// only recovery (its TidOf keeps reading the payload — the ONE
/// legitimate see-through). A POLICY bump per the v9 precedent: no new
/// op, no new type encoding, no declared-surface row — the op stream
/// is byte-identical before/after — but old artifacts are NOT
/// behavior-identical (the same `istype` bytes answer differently
/// under the new engine), so the v8 no-bump shield fails and the byte
/// is what says which `is` law an artifact's answers belong to. The
/// bump's cost is refusing pre-packed v10 wire artifacts — forcing a
/// re-pack under the law their bytes will actually run with.
/// v10: the general scan/classify + builder surface (json-perf batch
/// phase 2) — new opcode-stream encodings (the `StrScan`/`StrStartsWith`
/// natives and the `StrBuf` builder's five), a new boot type (`StrBuf`,
/// type id 17, kind tag 15) and a new declared-surface row
/// (`NativeTy::StrBuf`) — the 7→8 precedent: a v9 engine rejects every
/// v10 artifact's new nats/kinds with the standard version error, so
/// stale artifacts must be refused, not misread.
/// v12: the char exorcism (nmap-hostvals batch phase 1) — the
/// enumerated `char` finishes dying and the wire moves with it: the
/// char prim tag (11) is WITHDRAWN from `PrimTy` (opcode 47 `Conv`'s
/// from/to operand bytes never carry it again — every codepoint now
/// rides a plain u32), const tag 3 (`ConstVal::Char`, decode-only dead
/// since the literal removal) is withdrawn, and opcode 48 (`StrCharAt`,
/// the char-register op) is REPLACED by `StrCodeAt` (91) — the op at
/// 48 is retired, NEVER re-meaninged: an old artifact fails at the
/// version byte first, and one that forced past it still fails loudly
/// (`bad opcode 48`). The new `Nat::StrFromCode` (21) and the reserved
/// `TY_CHAR` boot row (a `Nil` shell holding the wire-stable ids fixed)
/// ride the same bump. Old v11 artifacts are refused — none may be
/// misread under the new law.
/// v14: the disposal surface — a new boot type (`DisposalContext`,
/// type id 22, kind tag 17) and new declared-surface rows
/// (`NativeTy::DisposalContext`) — the v10
/// precedent: an artifact compiled here may reference the new boot id
/// or kind, which an older engine can neither place in its boot table
/// nor decode, so stale artifacts are refused at the version byte
/// instead of misread.
/// v15: the disposal dispatch — the binary gains a per-type `dispose`
/// section beside the vtables (entries as `(ty, func)`, one row per
/// type implementing `Disposal`). The v14 interim carried the surface
/// decl-only and had no such section, so a stale v14 artifact would
/// misparse the func table as disposal rows — refused at the version
/// byte, the v10 precedent again.
/// v16: exports on the wire — a declared-surface change. The encoded
/// program now carries its full exports after the main
/// tables: the namespace head, exported fns (with their async/host
/// rows), consts, the carried type descriptors + scope blocks + type
/// exports, trait decls, impl registrations (both ABI lists), the
/// native rows with their ambient bits — plus a reserved
/// length-prefixed inherent-impl table (zero rows, populated by the
/// linkable-classes phase within the same format version). A consumer
/// can no longer rebuild the exports
/// from `.d.rut` text (impl→fn-local ids, trait-table indices,
/// namespace/host rows are not derivable without guesswork), so stale
/// v15 artifacts — which carry no exports section — are refused with
/// the standard version error.
/// v20: the `builtin trait` row kind is GONE — the select + type-surface
/// plan's lanes 3+4. `Future<T>` and `RunContext` became CLOSED builtin
/// structs (native type tags 5/6; `TyKind::Future { elem }` kind tag 18 —
/// the async handle, engine-minted only), `Iterable`/`Disposal` became
/// the bracket markers, and the engine-trait export rows left
/// `ModuleExports::core`. The inherent-method rows gained the
/// designated-slot marker byte (`ExportedMethod::marker`), so a stale
/// v19 artifact misparses the first marked method row — refused with
/// the standard version error, the v15 precedent.
/// v17: owner-anchored instantiation — a declared-surface change.
/// Type exports gain their generic parameter lists, and the program
/// carries its instantiation ledger (type rows + fn identities, each
/// keyed by `(owner pkg, decl, arguments)`), so link unifies rows
/// sharing a key into ONE program-wide instantiation and a consumer
/// can resolve its requests against a packaged binary's ledger.
/// Stale v16 artifacts carry neither — refused with the standard
/// version error. The v17 exports also POPULATED the inherent-impl
/// table v16 reserved (the reservation paid off — that half of the
/// linkable-classes phase rode without a bump).
/// v18: the linkable-classes phase, declared-surface half — the
/// exports gain their exported GENERIC fns (`decode_json<T>` and
/// friends: name + parameter names + the `#<param>`-spelled
/// signature). A generic fn's body exists per argument list, so the
/// consumer mints the mirror instantiation and requests the body from
/// the owner; the signature is what the call site typechecks against.
/// Stale v17 artifacts carry no fn-generics section — refused with the
/// standard version error.
/// v19: the builder leaves the engine (the host strbuild pkg) — the
/// `TyKind::StrBuf` kind (tag 15) and `NativeTy::StrBuf` (tag 2) are
/// WITHDRAWN, never re-meaninged, and the five `Nat::StrBuf*` rows
/// (16–20) die with them — every later nat's tag shifts down (the
/// tags are positional). An artifact compiled under v18 or earlier
/// carries the withdrawn kind, the withdrawn native row, or the
/// shifted nat tags, so stale artifacts are refused at the version
/// byte, the v12 precedent.
/// v21: the structural-interfaces fork (the select + type-surface plan's
/// lane 6). `trait` and `impl I for T` are GONE — at this fork observed
/// capability rode the member set, so the exports' impl-registration
/// rows (`ExportedImpl`), the native-iface table (`NativeTrait`, already
/// empty since v20), and the `ImplMethod` instantiation-ledger tag (2)
/// all leave the wire. Interfaces themselves cross exactly as traits
/// did (`ExportedIface`, the same layout — renamed, not re-shaped), the
/// vtable + `CallI` slot dispatch is unchanged, and `IsTrait` keeps its
/// opcode/tag as the capability probe under its new name `IsIface`.
/// (v29 supersedes the member-shape half: conformance is declared, a
/// type's head names its interfaces.)
/// Old v20 artifacts are refused at the version byte.
/// v22: generic bodies ride the binary — the templates section. After
/// the exports, the wire carries the template index (first fid, then
/// one row per exported generic decl: kind tag, name(s), the
/// `#<param>` placeholder rows, the bound names, the body's fid, and
/// the row's bound-member stubs) — the bodies themselves are ordinary
/// funcs inside the template window. A consumer-spelled shape
/// monomorphizes at link from these rows; NO source rides the binary
/// anymore (v21's generic-source riding is dead — its artifacts are
/// v21 binaries, refused here). Stale v21 artifacts refuse with the
/// standard version error; the recipe is re-pack + re-tag + `rut
/// install` re-pin (old CDN pins die at this gate, by law).
/// v23: the legacy-tables cut — the retired `WELL_KNOWN` rows and the
/// reserved boot shells are removed and the symbol/boot ids renumbered
/// dense; the exports section drops the retired namespace head's filler
/// byte. Every earlier artifact refuses at this byte.
/// v24: the field dial crosses units — every `Data` row's fields gain
/// one vis tag byte (the member-visibility dial: pub / pub(pkg) /
/// pub(super) / private; the member-vis field plan's Act 1). The used
/// module's export rows now answer the `.field` gate for a record this unit
/// holds no decl for, closing the cross-package field gap. Stale v23
/// artifacts misparse the first tagged field row — refused with the
/// standard version error; the recipe is re-pack + re-tag + `rut
/// install` re-pin.
/// v25: the poison type's boot row (the tykind-err lane) — `TyKind::Err`
/// at boot id 20 (kind tag 19). The boot prefix rides the wire, so the
/// extra row shifts every non-boot dense id: a v24 artifact's type table
/// misaligns under the new boot line — refused with the standard version
/// error; the recipe is re-pack + re-tag + `rut install` re-pin.
/// v26: one block per scope — a scope's type block registers ONCE in a
/// table (`TypeTable::use_block` no longer appends a later export
/// record's re-shipped copy of an already-registered scope). Exports
/// built under the fix carry one copy of every carried block, so a
/// consumer may read each block as running from its base to the next
/// base. A v25 export record still carries the stale copies BETWEEN two
/// live bases; the
/// consumer attributes them to the scope below, a structural spelling
/// (`intern`) then leaves the table through the wrong scope, and the VM
/// dies at boot on an out-of-range type id. Refused with the standard
/// version error; the recipe is re-pack the directory.
/// v27: a re-export is an export row — the exports section's fn rows
/// gain a declaring-unit scope tag, and its type and generic-fn rows
/// gain an owner tag (the `pub use` re-export's DECLARING package). A
/// v26 export record
/// has neither tag; the decoder would read the next row's bytes as the
/// tag, misparse the section, and bind a re-exported name to whatever id
/// happens to sit there. Refused with the standard version error; the
/// recipe is re-pack the directory.
/// v28: the ambient-vocabulary flip — core's callable surface goes
/// import-gated. THREE wire-visible changes in one bump: (1) the
/// retired natives leave the `Nat` enum MID-RUN — `Nat::BytesClone`
/// (the `b.clone()` member) at tag 7 and `Nat::StrScan` (the fused
/// json tokenizer scan) at tag 14 are WITHDRAWN, never re-meaninged,
/// and every later nat's tag shifts down (the tags are positional, the
/// v19 shift law). (2) `StrStartsWith`'s argv arity changes 2→1 — the
/// `from` parameter retired with the `scan` member (offset cases spell
/// `slice(pos, len)`); an old artifact's 2-arg call misreads the new
/// native's arguments. (3) the codec vocabulary crosses: new
/// `Op::DecodeUtf8 { dst, src, ty }` opcode (the strict decode — the op
/// carries its tuple type, the MakeOpt law) and the `DecodeUtf8Lossy`
/// nat. The AMBIENT BITS themselves are data the exports section
/// carries, but the flip is a LAW, not a format: the declared-surface
/// rows change which names bind use-less, and only this engine's law
/// says how. Retired members (`str.code`/`scan`/`encode`,
/// `bytes.decode`/`clone`) diagnose as ordinary member misses in
/// either engine — but stale artifacts run under the WRONG surface
/// law, so they refuse at this byte. Every compiled artifact re-packs
/// ("stale bytes re-pack, they never load back"); std zips are source,
/// they just re-compile.
/// v29 carries THREE laws at once. (1) the one-sequence law — `[T]`
/// grows in place. Two new natives, `Nat::ArrPush` (tag 17) and
/// `Nat::ArrPop` (tag 18), appended after `DecodeUtf8Lossy` (nat tags
/// are positional, the v19 shift law). A v28 artifact carries no
/// push/pop call and remains behavior-identical for its own op stream,
/// but the engine's sequence law changed (a `[T]` is growable,
/// `push`/`pop` are its members) and the byte is what says which law
/// an artifact's bytes belong to; every compiled artifact re-packs at
/// its source. (2) the map kind — `TyKind` gains `Map { key, val }` at
/// kind tag 20 (the keyed table `map<K, V>`). No old artifact decodes:
/// VERSION is the only gate, and the new tag is unreachable in a v28
/// stream (the old codec answered "bad type kind tag 20"). There is no
/// `Set` kind — a set is `map<K, nil>`. (3) the declared-conformance
/// law — a type implements an interface only by naming it on its own
/// head. Every exported type row carries its crossable declared impl
/// rows (`ExportedType::impls`), so a consumer reads the declaration
/// instead of re-discovering the member set; `IfaceMethod` carries the
/// member's receiver/async flags, so a cross-package declaration is
/// checkable without the interface's AST; and the linked program
/// carries its `type_impls` declaration pairs — the runtime `is`
/// truth. A v28 artifact carries none of these (its type export rows
/// end at the owner tag, its iface methods end at `ret`, and the
/// program has no pair table), so it would misparse the section and
/// bind conformance by shape. Refused with the standard version error;
/// the recipe is re-pack + re-tag + `rut install` re-pin.
/// v30: the one-record law — the type export row drops its `is_class`
/// byte (one record form; the field `FieldVis` rows are the whole
/// literal gate now), so a v29 export row would shift every following
/// byte by one. Stale bytes re-pack ("stale bytes re-pack, they never
/// load back"); std zips are source, they just re-compile.
/// v31: the marker cut — the `[iterable]` and `[constructor]` bracket
/// markers are GONE (the designated-member law they rode is superseded:
/// `for..of` takes a sequence only, and a struct's call form is the
/// newtype mint — `[disposal]` is the one marker left). The wire's
/// marker byte keeps its shape but its closed set is {0 none,
/// 1 `[disposal]`}: the v20 codes 2/3 are WITHDRAWN, never re-meaninged,
/// and the retired marker words leave `WELL_KNOWN` (the survivors
/// renumbered dense, the v23 precedent). A v30 artifact compiled from
/// a marked member carries a withdrawn code — refused at this byte;
/// the recipe is re-pack + re-tag + `rut install` re-pin.
/// v32: the type question's one spelling — the `type_id<T>()`
/// pseudo-call and the `is` keyword died. Their well-known rows left
/// the table (`typeid`/`typeof` appended at the end), so every
/// instance-local name id in a v31 artifact would decode one row
/// early; and the two probe opcodes are WITHDRAWN (the old 39
/// `IsType` / 40 `IsIface` tags answer `bad opcode` now, never
/// re-meaninged — the v12 precedent), so a v31 artifact's probe ops
/// refuse at decode instead of answering by a law their producer
/// never wrote. The type question's three homes are `typeid T ==
/// typeid U` (static), `opaque::downcast<T>` (erased), and the
/// reflection door (the core-reflect plan's). Refused with the
/// standard version error at the gate; the recipe is re-pack +
/// re-tag + `rut install` re-pin.
/// v33: the one-construction law — the type export row drops its
/// `newtype` byte (the positional one-field decl is gone: one shape
/// grammar, the braced field list, and no compiler-provided call
/// form — construction is a struct method or a record literal). A
/// v32 export row would shift every following byte by one. Stale
/// bytes re-pack ("stale bytes re-pack, they never load back"); std
/// zips are source, they just re-compile.
/// v34: the const field law's wire byte — each `Data` field row gains
/// one byte after the vis byte (a v33 row shifts every following
/// byte). Stale bytes re-pack ("stale bytes re-pack, they never load
/// back"); std zips are source, they just re-compile.
/// v35: the float math law — the float primitives' own ambient member
/// surface. TWO vocabulary movements at once. (1) the 54 float
/// `Nat` rows append at the enum's tail (tags 26..79, the v19
/// positional law — compatible alone). (2) the 27 member names
/// (`sqrt`..`signum`) append at `WELL_KNOWN`'s tail — and THAT is
/// the bump: the name table serializes only the instance-local tail
/// with the well-known range implied by the format, so the append
/// re-bases every local id an old artifact carries and the artifact
/// would decode one name early everywhere. Refused with the standard
/// version error; the recipe is re-pack + re-tag + `rut install`
/// re-pin ("stale bytes re-pack, they never load back"); std zips
/// are source, they just re-compile.
/// v36: the one-signature law — the wire carries ONE signature shape.
/// `params[0]` is the receiver: every signature table (`IfaceMethod`,
/// `FuncCode`, `ExportedMethod`) now spells the receiver as its first
/// parameter where the member bears `self`, and the three redundant
/// flag bytes (`IfaceMethod.has_self`, `FuncCode.is_method`,
/// `ExportedMethod.has_self`) leave the wire — no second encoding. The
/// `CallM` opcode (tag 16) is WITHDRAWN with them (`Call` is the one
/// direct call; the old tag answers `bad opcode` now, never
/// re-meaninged — the v32 probe precedent): `a.x(y)` and `A::x(a, y)`
/// lower to the same `Call`, the receiver `argv[0]`. A v35 artifact's
/// signatures exclude the receiver, so every method signature would
/// decode one parameter short. Refused with the standard version
/// error; the recipe is re-pack + re-tag + `rut install` re-pin; std
/// zips are source, they just re-compile.
/// v37: the vocabulary amendment v3 — the raw type-id word is
/// `__builtin_typeof` (the `typeid` spelling died), the type-position
/// `typeof` lane is gone, and `core::ty::is_same_type` joins as the
/// ungated static question. The WELL_KNOWN rows `typeid`/`typeof`
/// left the table and the survivors renumbered dense (the v32
/// deletion precedent): a v36 artifact's float-member ids (97..)
/// would decode two rows off, so every stale artifact refuses with
/// the standard version error; the recipe is re-pack + re-tag +
/// `rut install` re-pin; std zips are source, they just re-compile.
/// v38: the manifest gate's origin marker — the three re-export row
/// kinds (`ExportedFn`, `ExportedGenericFn`, `ExportedType`) gain one
/// bool after their last field (`gated_origin`: the row's origin is
/// the declaring pkg's manifest-gated surface, `core::reflect` — the
/// importing unit binds it only when its OWN manifest declares the
/// capability). A v37 artifact's rows decode without the bit, so
/// every stale artifact refuses with the standard version error; the
/// recipe is re-pack + re-tag + `rut install` re-pin; std zips are
/// source, they just re-compile.
/// `RUTC` is the compiler/VM value wire and the wasm handoff — never a
/// file artifact and never a `.rutbundle` member.
/// v39: the export-row linkage byte — each `ExportedFn` row gains one
/// linkage byte at its tail (after `gated_origin`), and each
/// `ExportedType` row gains one before its `impls` count.
/// A v38 row would decode the byte as the next row's first byte,
/// so every stale artifact refuses with the standard version error;
/// the recipe is re-pack + re-tag + `rut install` re-pin; std zips
/// are source, they just re-compile.
/// v40: the kind law — `TyKind` gains `AsyncFrame { fields, host }` at
/// kind tag 21 (`u8(21); u8(host); u32(fields.len()); <tag-8 field
/// bytes>`) and `Data` is renamed `Struct` (tag 8, byte-for-byte). The
/// frame family is the row's KIND, never its name's prefix. A v39
/// stream never carries tag 21 (the old codec answered "bad type kind
/// tag 21"), but the kind rename moves no bytes — the bump is the
/// discipline line every vocabulary movement takes. Refused with the
/// standard version error; the recipe is re-pack + re-tag +
/// `rut install` re-pin; std zips are source, they just re-compile.
/// v41: the id law — the table and exports serialize as scope blocks;
/// every id is a packed (scope, local) u32; dense numbering is gone.
/// Refused with the standard version error; the recipe is re-pack +
/// re-tag + `rut install` re-pin; std zips are source, they just
/// re-compile.
pub const VERSION: u32 = 41;
