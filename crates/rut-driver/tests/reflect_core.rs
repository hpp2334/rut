//! The `builtin::reflect` core pins (phase 3B): every door of the
//! reflect surface, probed end to end through the compiled-and-run
//! program. json is NOT involved — each fixture spells a `dump(v:
//! reflect::Value) -> str` renderer over the surface's own `reflect::Kind` walk, and the
//! probe's assembled report is pinned VERBATIM: the strings are the
//! law (a changed answer changes the pin).
//!
//! Covered here: every `reflect::Kind` shape; `field`/`set_field` and the pub
//! face; const fields (`field(i)` reads the construction-set value,
//! `set_field` refuses, `of_struct` is total over them); the
//! nil-never-panic law (wrong kind / out of bounds answer `nil`) and
//! the family-widening death pin (an I32 box answers `get::<i64>()`
//! nil); `entries` unordered snapshot semantics and the set's nil
//! half; the construction doors (`of_struct`/`of_array`/`of_map`/
//! `of_enum_member`/`of_option`) as total-or-nil; `get::<T>`'s concrete
//! half (through interface seals), interface half (by declaration,
//! never-boxed pairs included), and the probe's rebirth pins (the
//! scenarios deleted with `7e2f2d8d`, re-asked on the reflection
//! side); `dispatch`'s inline static run with honestly sealed results;
//! `reflect::type_of` feeding construction; and a used package's struct
//! reflected by its consumer.

mod common;
use common as rut_vm;
use rut_host::RutStringHandle;
/// Compile one root pkg over the auto core with the reflect capability
/// declared, flatten, verify, and hand back a live VM.
fn vm_for(src: &str) -> rut_vm::interp::Vm {
    let manifest = rut_driver::Manifest {
        builtin: rut_driver::Builtin { reflect: true },
        ..rut_driver::Manifest::lib("app", &[])
    };
    let out = rut_driver::Session::builder()
        .bundle(
            rut_driver::BundleBuilder::module("app", src)
                .manifest(manifest)
                .build(),
        )
        .build()
        .compile()
        .expect("compile");
    assert!(
        common::GraphOutput::from_compiled(out.clone())
            .diags
            .is_empty(),
        "{:?}",
        common::GraphOutput::from_compiled(out.clone()).diags
    );
    let prog = common::GraphOutput::from_compiled(out.clone())
        .program
        .expect("linked");
    let hosts = common::HostRegistry::new();
    let limits = rut_vm::interp::Limits {
        fuel: Some(4_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
    };
    rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(prog))
        .limits(limits)
        .hosts(hosts)
        .build()
        .expect("vm")
}

/// Compile `src` over the shared dump library and run the named offer,
/// answer-string out.
fn probe(src: &str, offer: &str) -> String {
    let full = format!("{}{}", DUMP_LIB, src);
    let mut vm = vm_for(&full);
    vm.call::<_, RutStringHandle>(offer, ())
        .expect("run")
        .to_string()
}

/// A two-package world: `probe_dep` (plain types, NO reflect
/// declaration) is used by `app`, which declares the capability —
/// the used package's surface is what the consumer reflects.
fn probe_world(root_src: &str, dep_src: &str, offer: &str) -> String {
    let root_manifest = rut_driver::Manifest {
        builtin: rut_driver::Builtin { reflect: true },
        ..rut_driver::Manifest::lib("app", &["probe_dep"])
    };
    let out = rut_driver::Session::builder()
        .bundle(
            rut_driver::BundleBuilder::module("app", &format!("{}{}", DUMP_LIB, root_src))
                .manifest(root_manifest)
                .pkg(
                    rut_driver::Pkg::builder("probe_dep", dep_src)
                        .manifest(rut_driver::Manifest::lib("probe_dep", &[]))
                        .build(),
                )
                .build(),
        )
        .build()
        .compile()
        .expect("compile");
    assert!(
        common::GraphOutput::from_compiled(out.clone())
            .diags
            .is_empty(),
        "{:?}",
        common::GraphOutput::from_compiled(out.clone()).diags
    );
    let prog = common::GraphOutput::from_compiled(out.clone())
        .program
        .expect("linked");
    let hosts = common::HostRegistry::new();
    let limits = rut_vm::interp::Limits {
        fuel: Some(4_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
    };
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(prog))
        .limits(limits)
        .hosts(hosts)
        .build()
        .expect("vm");
    vm.call::<_, RutStringHandle>(offer, ())
        .expect("run")
        .to_string()
}

/// The shared probe renderer. `dump` walks `reflect::Kind` and renders every
/// shape it can reach; `Interface` is a canary arm (the value side
/// never reports it). Facts outside `dump` ride if-STATEMENTS with
/// pre-computed tokens — the value-form `if` with a call in an arm
/// mis-lowers today (a known language bug, unfixed here), and the
/// pins must not ride it.
const DUMP_LIB: &str = r#"
import { reflect } from "builtin";

// one decimal digit as a str
function dig(n: int32) -> string {
    return string::from_code(48 + n as uint32);
}

// a decimal number (the pin values fit i32)
function num(n: int32) -> string {
    if (n < 0) { return string::join(["-", num(-n)]); }
    if (n < 10) { return dig(n); }
    return string::join([num(n / 10), dig(n % 10)]);
}

// an optional view: the miss renders "nil"
function dump_opt(v: ?reflect::Value) -> string {
    if (v == nil) { return "nil"; }
    return dump(v!);
}

// a record's fields: name=view in declaration order; a hidden field
// renders "nil" (the public face)
function dump_fields(v: reflect::Value) -> string {
    let t = v.type_of();
    let parts: [string] = [];
    let i = 0;
    while (i < t.field_count()) {
        if (i > 0) { parts.push(","); }
        parts.push(t.field_name(i));
        parts.push("=");
        parts.push(dump_opt(v.field(i)));
        i = i + 1;
    }
    return string::join(["{", string::join(parts), "}"]);
}

// an array's elements
function dump_elems(v: reflect::Value) -> string {
    let parts: [string] = [];
    let i = 0;
    while (i < v.length()!) {
        if (i > 0) { parts.push(","); }
        parts.push(dump(v.at(i)!));
        i = i + 1;
    }
    return string::join(["[", string::join(parts), "]"]);
}

// a map's entries: an unordered snapshot
function dump_pairs(v: reflect::Value) -> string {
    let ps = v.entries()!;
    let parts: [string] = [];
    let i = 0;
    while (i < ps.length()) {
        if (i > 0) { parts.push(","); }
        parts.push(string::join([dump(ps[i].0), "=", dump(ps[i].1)]));
        i = i + 1;
    }
    return string::join(["map{", string::join(parts), "}"]);
}

function dump(v: reflect::Value) -> string {
    return when (v.kind()) {
        reflect::Kind::Nil -> "nil",
        reflect::Kind::Boolean -> if (v.get::<boolean>()!) { "bool:true" } else { "bool:false" },
        reflect::Kind::I8 -> string::join(["i8:", num(v.get::<int8>()! as int32)]),
        reflect::Kind::I16 -> string::join(["i16:", num(v.get::<int16>()! as int32)]),
        reflect::Kind::I32 -> string::join(["i32:", num(v.get::<int32>()!)]),
        reflect::Kind::I64 -> string::join(["i64:", num(v.get::<int64>()! as int32)]),
        reflect::Kind::U8 -> string::join(["u8:", num(v.get::<uint8>()! as int32)]),
        reflect::Kind::U16 -> string::join(["u16:", num(v.get::<uint16>()! as int32)]),
        reflect::Kind::U32 -> string::join(["u32:", num(v.get::<uint32>()! as int32)]),
        reflect::Kind::U64 -> string::join(["u64:", num(v.get::<uint64>()! as int32)]),
        reflect::Kind::F32 -> "f32",
        reflect::Kind::F64 -> "f64",
        reflect::Kind::String -> string::join(["str:", v.get::<string>()!]),
        reflect::Kind::Bytes -> string::join(["bytes:", num(v.get::<bytes>()!.length())]),
        reflect::Kind::Optional -> if (v.is_nil()) { "opt:nil" } else { string::join(["opt:", dump(v.unwrap()!)]) },
        reflect::Kind::Array -> dump_elems(v),
        reflect::Kind::Map -> dump_pairs(v),
        reflect::Kind::Enum -> string::join(["enum:", v.get_enum_member()!]),
        reflect::Kind::Struct -> string::join([v.type_of().name(), dump_fields(v)]),
        reflect::Kind::Interface -> "iface:never", // the value side never reports it
        reflect::Kind::Function -> "function",
        reflect::Kind::Opaque -> "opaque",
    };
}
"#;

// ---- every reflect::Kind shape ----

const KINDS_SRC: &str = r#"
export struct Point {
    public x: int32;
    public y: int32;
    public function new(x: int32, y: int32) -> Point { return Point { x: x, y: y }; }
}

export enum Color { Red, Green }

export interface Shape { function area(self) -> int32; }
export struct Circle implement Shape {
    public r: int32;
    public function new(r: int32) -> Circle { return Circle { r: r }; }
    public function area(self) -> int32 { return self.r * self.r; }
}

function twice(x: int32) -> int32 { return x * 2; }

offer function main() -> string {
    let out: [string] = [];
    // the nil value and the twelve primitives (each with its spelled
    // type argument — the surface's exact-count refusal demands it)
    out.push(dump(reflect::Value::of_nil()));
    out.push(dump(reflect::Value::of::<boolean>(true)));
    out.push(dump(reflect::Value::of::<boolean>(false)));
    out.push(dump(reflect::Value::of::<int8>(-8)));
    out.push(dump(reflect::Value::of::<int16>(16)));
    out.push(dump(reflect::Value::of::<int32>(-32)));
    out.push(dump(reflect::Value::of::<int64>(64)));
    out.push(dump(reflect::Value::of::<uint8>(8)));
    out.push(dump(reflect::Value::of::<uint16>(16)));
    out.push(dump(reflect::Value::of::<uint32>(32)));
    out.push(dump(reflect::Value::of::<uint64>(64)));
    // the floats: dump carries the kind; the value rides the fact token
    let f32v = reflect::Value::of::<float32>(1.5);
    let f32tok = "f32=wrong";
    if (f32v.get::<float32>()! == 1.5) { f32tok = "f32=1.5"; }
    out.push(f32tok);
    let f64v = reflect::Value::of::<float64>(2.25);
    let f64tok = "f64=wrong";
    if (f64v.get::<float64>()! == 2.25) { f64tok = "f64=2.25"; }
    out.push(f64tok);
    // str, bytes
    out.push(dump(reflect::Value::of::<string>("hey")));
    out.push(dump(reflect::Value::of::<bytes>(bytes::from([72, 105]))));
    // containers
    out.push(dump(reflect::Value::of::<[int32]>([1, 2, 3])));
    out.push(dump(reflect::Value::of::<map<string, int32>>(map::<string, int32>{ "a": 1 })));
    // enum, struct
    out.push(dump(reflect::Value::of::<Color>(Color::Green)));
    out.push(dump(reflect::Value::of::<Point>(Point::new(1, 2))));
    // an interface-sealed value: the kind resolves through the seal to
    // the payload cell's exact type — the value side never reports
    // Interface
    let sealed: Shape = Circle::new(3);
    out.push(dump(reflect::Value::of::<Shape>(sealed)));
    // function, opaque
    out.push(dump(reflect::Value::of::<function(int32) -> int32>(twice)));
    let o: opaque = opaque(7);
    out.push(dump(reflect::Value::of::<opaque>(o)));
    // the opt boxes (of_option is the one mint) and the tuple record
    out.push(dump(reflect::Value::of_option(reflect::type_of::<?int32>(), reflect::Value::of::<int32>(5))!));
    out.push(dump(reflect::Value::of_option(reflect::type_of::<?int32>(), nil)!));
    out.push(dump(reflect::Value::of::<(uint32, boolean)>((9 as uint32, true))));
    return string::join(out);
}
"#;

#[test]
fn every_kind_shape_dumps_verbatim() {
    let out = probe(KINDS_SRC, "main");
    assert_eq!(out, "nilbool:truebool:falsei8:-8i16:16i32:-32i64:64u8:8u16:16u32:32u64:64f32=1.5f64=2.25str:heybytes:2[i32:1,i32:2,i32:3]map{str:a=i32:1}enum:GreenPoint{x=i32:1,y=i32:2}Circle{r=i32:3}functionopaqueopt:i32:5opt:nil(uint32, boolean){0=u32:9,1=bool:true}", "the kind walk's report: {out}");
}

// ---- the pub face: hidden fields read nil, write false, and still
// LIST on the type side ----

const PUB_FACE_SRC: &str = r#"
export struct Doc {
    public a: int32;
    sec: string;
    public function new(a: int32, sec: string) -> Doc { return Doc { a: a, sec: sec }; }
}

offer function main() -> string {
    let out: [string] = [];
    let v = reflect::Value::of::<Doc>(Doc::new(4, "rut"));
    // the public face: field(1) on the private field is nil; field(0) reads
    out.push(string::join(["f0=", dump(v.field(0)!)]));
    out.push(string::join(["f1=", dump_opt(v.field(1))]));
    // the write gate: the private field refuses, the public field lands
    let w = reflect::Value::of::<Doc>(Doc::new(4, "rut"));
    let w1 = "set1=false";
    if (w.set_field(1, reflect::Value::of::<string>("x"))) { w1 = "set1=true"; }
    out.push(w1);
    let w0 = "set0=false";
    if (w.set_field(0, reflect::Value::of::<int32>(9))) { w0 = "set0=true"; }
    out.push(w0);
    out.push(string::join(["after0=", dump(w.field(0)!)]));
    // the type side still LISTS the hidden field: names and types are
    // not secrets, only the visibility dial is
    let t = v.type_of();
    out.push(string::join(["count=", num(t.field_count())]));
    out.push(string::join(["name0=", t.field_name(0)]));
    out.push(string::join(["name1=", t.field_name(1)]));
    out.push(string::join(["type0=", t.field_type(0)!.name()]));
    out.push(string::join(["type1=", t.field_type(1)!.name()]));
    let vis0 = "vis0=false";
    if (t.field_visible(0)) { vis0 = "vis0=true"; }
    out.push(vis0);
    let vis1 = "vis1=false";
    if (t.field_visible(1)) { vis1 = "vis1=true"; }
    out.push(vis1);
    // of_struct refuses: every field must be public to build
    let built = reflect::Value::of_struct(t, [reflect::Value::of::<int32>(1), reflect::Value::of::<string>("s")]);
    let b = "of_struct=hit";
    if (built == nil) { b = "of_struct=nil"; }
    out.push(b);
    return string::join(out);
}
"#;

#[test]
fn the_pub_face_hides_reads_and_writes_but_still_lists_names() {
    let out = probe(PUB_FACE_SRC, "main");
    assert_eq!(out, "f0=i32:4f1=nilset1=falseset0=trueafter0=i32:9count=2name0=aname1=sectype0=int32type1=stringvis0=truevis1=falseof_struct=nil", "the pub face's report: {out}");
}

// ---- the visibility dial: field_visible answers the `public` crossing
// bit only — true for `public`, false for `public(pkg)` and private ----

const VIS_DIAL_SRC: &str = r#"
export struct Trio {
    public a: int32;
    public(pkg) b: int32;
    c: int32;
    public function new(a: int32, b: int32, c: int32) -> Trio { return Trio { a: a, b: b, c: c }; }
}

offer function main() -> string {
    let out: [string] = [];
    let v = reflect::Value::of::<Trio>(Trio::new(1, 2, 3));
    let t = v.type_of();
    let a = "visible(0)=false";
    if (t.field_visible(0)) { a = "visible(0)=true"; }
    out.push(a);
    let b = "visible(1)=true";
    if (!t.field_visible(1)) { b = "visible(1)=false"; }
    out.push(b);
    let c = "visible(2)=true";
    if (!t.field_visible(2)) { c = "visible(2)=false"; }
    out.push(c);
    out.push(string::join(["field(0)=", dump(v.field(0)!)]));
    let f1 = "field(1)=hit";
    if (v.field(1) == nil) { f1 = "field(1)=nil"; }
    out.push(f1);
    let f2 = "field(2)=hit";
    if (v.field(2) == nil) { f2 = "field(2)=nil"; }
    out.push(f2);
    return string::join(out);
}
"#;

#[test]
fn field_visible_answers_only_the_public_crossing_bit() {
    let out = probe(VIS_DIAL_SRC, "main");
    assert_eq!(
        out,
        "visible(0)=truevisible(1)=falsevisible(2)=falsefield(0)=i32:1field(1)=nilfield(2)=nil",
        "the visibility dial's report: {out}"
    );
}

// ---- const fields: slots like any other on the read side, the
// absolute write gate on the reflect side, total over of_struct ----

const CONST_FIELDS_SRC: &str = r#"
export struct Tick {
    public const step: int32;
    public hits: int32 = 0;
    public function new(step: int32, hits: int32) -> Tick { return Tick { step: step, hits: hits }; }
}

offer function main() -> string {
    let out: [string] = [];
    // field(i) reads the CONSTRUCTION-set value — the const field is a
    // slot like any other
    let v = reflect::Value::of::<Tick>(Tick::new(7, 1));
    out.push(string::join(["step=", dump(v.field(0)!)]));
    out.push(string::join(["hits=", dump(v.field(1)!)]));
    // the write gate's reflect side: the const field refuses, the
    // mutable field lands (field_laws' absolute gate)
    let w = reflect::Value::of::<Tick>(Tick::new(7, 1));
    let wstep = "set-step=false";
    if (w.set_field(0, reflect::Value::of::<int32>(9))) { wstep = "set-step=true"; }
    out.push(wstep);
    let whits = "set-hits=false";
    if (w.set_field(1, reflect::Value::of::<int32>(5))) { whits = "set-hits=true"; }
    out.push(whits);
    out.push(string::join(["after=", dump(w.field(1)!)]));
    // const is not hidden: the visibility dial answers public
    let t = v.type_of();
    let vis = "vis=false";
    if (t.field_visible(0)) { vis = "vis=true"; }
    out.push(vis);
    // of_struct is TOTAL over const fields: the given value fills the
    // const slot (construction is the one writer, and this is one)
    let built = reflect::Value::of_struct(t, [reflect::Value::of::<int32>(3), reflect::Value::of::<int32>(4)])!;
    out.push(dump(built));
    out.push(string::join(["built-step=", dump(built.field(0)!)]));
    return string::join(out);
}
"#;

#[test]
fn const_fields_read_construction_refuse_writes_and_build_totally() {
    let out = probe(CONST_FIELDS_SRC, "main");
    assert_eq!(out, "step=i32:7hits=i32:1set-step=falseset-hits=trueafter=i32:5vis=trueTick{step=i32:3,hits=i32:4}built-step=i32:3", "the const-field report: {out}");
}

// ---- the nil-never-panic law and the family-widening death pin ----

const MISSES_SRC: &str = r#"
export struct Pt { public x: int32; }

offer function main() -> string {
    let out: [string] = [];
    // THE death pin: an I32 box answers get::<int64>() nil (no family
    // widening) and get::<int32>() hit; the i64 box refuses the narrowing
    let i = reflect::Value::of::<int32>(5);
    let wide = "get<i64>=hit";
    if (i.get::<int64>() == nil) { wide = "get<i64>=nil"; }
    out.push(wide);
    let exact = "get<i32>=nil";
    if (i.get::<int32>()! == 5) { exact = "get<i32>=hit"; }
    out.push(exact);
    let narrow = "get<i8>=hit";
    if (reflect::Value::of::<int64>(5).get::<int8>() == nil) { narrow = "get<i8>=nil"; }
    out.push(narrow);
    // wrong-kind leaf reads answer nil, never panic
    let k1 = "get<bool>=hit";
    if (i.get::<boolean>() == nil) { k1 = "get<bool>=nil"; }
    out.push(k1);
    let k2 = "get<str>=hit";
    if (i.get::<string>() == nil) { k2 = "get<str>=nil"; }
    out.push(k2);
    let k3 = "get<i32>-on-str=hit";
    if (reflect::Value::of::<string>("s").get::<int32>() == nil) { k3 = "get<i32>-on-str=nil"; }
    out.push(k3);
    // the leaf hits: each width recovers its own spelling
    out.push(dump(reflect::Value::of::<int8>(3)));
    let f = reflect::Value::of::<float64>(2.25);
    let fh = "get<f64>=wrong";
    if (f.get::<float64>()! == 2.25) { fh = "get<f64>=hit"; }
    out.push(fh);
    let bh = "get<bool>=wrong";
    if (reflect::Value::of::<boolean>(true).get::<boolean>()!) { bh = "get<bool>=hit"; }
    out.push(bh);
    // len: Array/Map answer counts, everything else answers nil
    out.push(string::join(["len-arr=", num(reflect::Value::of::<[int32]>([1, 2, 3]).length()!)]));
    out.push(string::join(["len-map=", num(reflect::Value::of::<map<string, int32>>(map::<string, int32>{ "a": 1, "b": 2 }).length()!)]));
    let l1 = "len-i32=hit";
    if (i.length() == nil) { l1 = "len-i32=nil"; }
    out.push(l1);
    let l2 = "len-str=hit";
    if (reflect::Value::of::<string>("s").length() == nil) { l2 = "len-str=nil"; }
    out.push(l2);
    let l3 = "len-struct=hit";
    if (reflect::Value::of::<Pt>(Pt { x: 1 }).length() == nil) { l3 = "len-struct=nil"; }
    out.push(l3);
    // at: in range answers, out of range (high AND negative) is nil, a
    // non-array is nil
    let arr = reflect::Value::of::<[int32]>([1, 2, 3]);
    out.push(string::join(["at1=", dump(arr.at(1)!)]));
    let a1 = "at3=hit";
    if (arr.at(3) == nil) { a1 = "at3=nil"; }
    out.push(a1);
    let a2 = "at-1=hit";
    if (arr.at(-1) == nil) { a2 = "at-1=nil"; }
    out.push(a2);
    let a3 = "at-str=hit";
    if (reflect::Value::of::<string>("s").at(0) == nil) { a3 = "at-str=nil"; }
    out.push(a3);
    // a `[?prim]` backing: the bounds miss is nil too, a nil ELEMENT is
    // the nil view, a present element is the opt view
    let opts: [?int32] = [7, nil, 9];
    let ov = reflect::Value::of::<[?int32]>(opts);
    out.push(string::join(["opt-at0=", dump(ov.at(0)!)]));
    let oe = "opt-at1=hit";
    if (ov.at(1) == nil) { oe = "opt-at1=nil"; }
    out.push(oe);
    let ob = "opt-at9=hit";
    if (ov.at(9) == nil) { ob = "opt-at9=nil"; }
    out.push(ob);
    // entries: every non-map view answers nil (a primitive box, a str,
    // an array, the flat nil)
    let e1 = "entries-i32=hit";
    if (i.entries() == nil) { e1 = "entries-i32=nil"; }
    out.push(e1);
    let e2 = "entries-str=hit";
    if (reflect::Value::of::<string>("s").entries() == nil) { e2 = "entries-str=nil"; }
    out.push(e2);
    let e3 = "entries-arr=hit";
    if (arr.entries() == nil) { e3 = "entries-arr=nil"; }
    out.push(e3);
    let e4 = "entries-nil=hit";
    if (reflect::Value::of_nil().entries() == nil) { e4 = "entries-nil=nil"; }
    out.push(e4);
    // the other read doors on wrong kinds: unwrap, get_enum_member,
    // field, set_field
    let u1 = "unwrap-i32=hit";
    if (i.unwrap() == nil) { u1 = "unwrap-i32=nil"; }
    out.push(u1);
    let g1 = "member-struct=hit";
    if (reflect::Value::of::<Pt>(Pt { x: 1 }).get_enum_member() == nil) { g1 = "member-struct=nil"; }
    out.push(g1);
    let fd = "field-i32=hit";
    if (i.field(0) == nil) { fd = "field-i32=nil"; }
    out.push(fd);
    let sf = "setfield-i32=true";
    if (!i.set_field(0, reflect::Value::of::<int32>(6))) { sf = "setfield-i32=false"; }
    out.push(sf);
    return string::join(out);
}
"#;

#[test]
fn misses_answer_nil_never_panic_and_never_widen() {
    let out = probe(MISSES_SRC, "main");
    assert_eq!(out, "get<i64>=nilget<i32>=hitget<i8>=nilget<bool>=nilget<str>=nilget<i32>-on-str=nili8:3get<f64>=hitget<bool>=hitlen-arr=3len-map=2len-i32=nillen-str=nillen-struct=nilat1=i32:2at3=nilat-1=nilat-str=nilopt-at0=opt:i32:7opt-at1=nilopt-at9=nilentries-i32=nilentries-str=nilentries-arr=nilentries-nil=nilunwrap-i32=nilmember-struct=nilfield-i32=nilsetfield-i32=false", "the nil-on-miss report: {out}");
}

// ---- entries: the unordered snapshot and the set's nil half ----

const ENTRIES_SRC: &str = r#"
function key_count(ps: [(reflect::Value, reflect::Value)], want: string) -> int32 {
    let n = 0;
    let i = 0;
    while (i < ps.length()) {
        if (ps[i].0.get::<string>()! == want) { n = n + 1; }
        i = i + 1;
    }
    return n;
}

function value_for(ps: [(reflect::Value, reflect::Value)], want: string) -> int32 {
    let v = 0 - 1;
    let i = 0;
    while (i < ps.length()) {
        if (ps[i].0.get::<string>()! == want) { v = ps[i].1.get::<int32>()!; }
        i = i + 1;
    }
    return v;
}

function pair_sum(ps: [(reflect::Value, reflect::Value)]) -> int32 {
    let s = 0;
    let i = 0;
    while (i < ps.length()) {
        s = s + ps[i].1.get::<int32>()!;
        i = i + 1;
    }
    return s;
}

offer function main() -> string {
    let out: [string] = [];
    // of_map mints a hash map; entries() is an unordered snapshot
    let v = reflect::Value::of_map(
        reflect::type_of::<map<string, int32>>(),
        [
            (reflect::Value::of::<string>("a"), reflect::Value::of::<int32>(1)),
            (reflect::Value::of::<string>("b"), reflect::Value::of::<int32>(2)),
            (reflect::Value::of::<string>("c"), reflect::Value::of::<int32>(3)),
        ],
    )!;
    let ps = v.entries()!;
    out.push(string::join([
        "len=", num(v.length()!), ",entries=", num(ps.length()),
        ",a=", num(key_count(ps, "a")), ",b=", num(key_count(ps, "b")),
        ",c=", num(key_count(ps, "c")),
        ",av=", num(value_for(ps, "a")), ",bv=", num(value_for(ps, "b")),
        ",cv=", num(value_for(ps, "c")), ",sum=", num(pair_sum(ps)),
    ]));
    // the snapshot: entries() answers a frozen array — the live map
    // grows, the taken snapshot does not
    let shot = v.entries()!;
    let live = v.get::<map<string, int32>>()!;
    live.put("d", 4);
    out.push(string::join([
        "live=", num(v.length()!), ",shot=", num(shot.length()),
        ",a=", num(key_count(shot, "a")), ",b=", num(key_count(shot, "b")),
        ",c=", num(key_count(shot, "c")), ",d=", num(key_count(shot, "d")),
        ",sum=", num(pair_sum(shot)),
    ]));
    // the set's nil value half: a map<K, nil>'s entries carry nil views
    let tags = reflect::Value::of::<map<string, nil>>(map::<string, nil>{ "x": nil, "y": nil });
    let tp = tags.entries()!;
    let tnil = 0;
    let tx = 0;
    let ty = 0;
    let ti = 0;
    while (ti < tp.length()) {
        if (tp[ti].1.kind() == reflect::Kind::Nil) { tnil = tnil + 1; }
        let k = tp[ti].0.get::<string>()!;
        if (k == "x") { tx = tx + 1; }
        if (k == "y") { ty = ty + 1; }
        ti = ti + 1;
    }
    out.push(string::join([
        "set=", num(tp.length()), ",nil=", num(tnil),
        ",x=", num(tx), ",y=", num(ty), ",tlen=", num(tags.length()!),
    ]));
    // duplicate keys: put semantics — the later pair wins, len counts
    // distinct keys
    let dup = reflect::Value::of_map(
        reflect::type_of::<map<string, int32>>(),
        [
            (reflect::Value::of::<string>("a"), reflect::Value::of::<int32>(1)),
            (reflect::Value::of::<string>("b"), reflect::Value::of::<int32>(2)),
            (reflect::Value::of::<string>("a"), reflect::Value::of::<int32>(9)),
        ],
    )!;
    let dp = dup.entries()!;
    out.push(string::join([
        "dup=", num(dup.length()!), ",count=", num(dp.length()),
        ",a=", num(key_count(dp, "a")), ",b=", num(key_count(dp, "b")),
        ",av=", num(value_for(dp, "a")), ",bv=", num(value_for(dp, "b")),
    ]));
    return string::join(out);
}
"#;

#[test]
fn entries_are_an_unordered_snapshot_with_the_set_nil_half() {
    let out = probe(ENTRIES_SRC, "main");
    assert_eq!(
        out,
        "len=3,entries=3,a=1,b=1,c=1,av=1,bv=2,cv=3,sum=6live=4,shot=3,a=1,b=1,c=1,d=0,sum=6set=2,nil=2,x=1,y=1,tlen=2dup=2,count=2,a=1,b=1,av=9,bv=2",
        "the entries report: {out}"
    );
}

// ---- the construction doors: total or nil ----

const CONSTRUCTION_SRC: &str = r#"
export struct Pt {
    public x: int32;
    public y: int32;
    public function new(x: int32, y: int32) -> Pt { return Pt { x: x, y: y }; }
}

export enum Color { Red, Green, Blue }

offer function main() -> string {
    let out: [string] = [];
    let t = reflect::type_of::<Pt>();
    // the total construction: every field, declaration order, exact
    // matches — the built value IS a Pt
    let built = reflect::Value::of_struct(t, [reflect::Value::of::<int32>(1), reflect::Value::of::<int32>(2)])!;
    out.push(dump(built));
    let back = "get<Pt>=nil";
    if (built.get::<Pt>() != nil) { back = "get<Pt>=hit"; }
    out.push(back);
    // missing field -> nil
    let m1 = "missing=hit";
    if (reflect::Value::of_struct(t, [reflect::Value::of::<int32>(1)]) == nil) { m1 = "missing=nil"; }
    out.push(m1);
    // extra field -> nil
    let m2 = "extra=hit";
    if (reflect::Value::of_struct(t, [reflect::Value::of::<int32>(1), reflect::Value::of::<int32>(2), reflect::Value::of::<int32>(3)]) == nil) {
        m2 = "extra=nil";
    }
    out.push(m2);
    // mismatched field type -> nil
    let m3 = "mismatch=hit";
    if (reflect::Value::of_struct(t, [reflect::Value::of::<string>("x"), reflect::Value::of::<int32>(2)]) == nil) { m3 = "mismatch=nil"; }
    out.push(m3);
    // a non-record type -> nil
    let m4 = "nonrecord=hit";
    if (reflect::Value::of_struct(reflect::type_of::<int32>(), []) == nil) { m4 = "nonrecord=nil"; }
    out.push(m4);
    // of_array: exact elements build, a wrong element refuses, a
    // non-array type refuses
    let arr = reflect::Value::of_array(reflect::type_of::<[int32]>(), [reflect::Value::of::<int32>(1), reflect::Value::of::<int32>(2)])!;
    out.push(dump(arr));
    let m5 = "array-elem=hit";
    if (reflect::Value::of_array(reflect::type_of::<[int32]>(), [reflect::Value::of::<string>("x")]) == nil) { m5 = "array-elem=nil"; }
    out.push(m5);
    let m6 = "array-type=hit";
    if (reflect::Value::of_array(reflect::type_of::<int32>(), []) == nil) { m6 = "array-type=nil"; }
    out.push(m6);
    // of_map: keys and values match the table's halves, a mismatched
    // half refuses (the matching law's nil, not a trap)
    let map = reflect::Value::of_map(
        reflect::type_of::<map<string, int32>>(),
        [(reflect::Value::of::<string>("k"), reflect::Value::of::<int32>(1))],
    )!;
    out.push(dump(map));
    let m7 = "map-key=hit";
    if (reflect::Value::of_map(reflect::type_of::<map<string, int32>>(), [(reflect::Value::of::<int32>(1), reflect::Value::of::<int32>(2))]) == nil) {
        m7 = "map-key=nil";
    }
    out.push(m7);
    let m8 = "map-val=hit";
    if (reflect::Value::of_map(reflect::type_of::<map<string, int32>>(), [(reflect::Value::of::<string>("k"), reflect::Value::of::<string>("v"))]) == nil) {
        m8 = "map-val=nil";
    }
    out.push(m8);
    // of_enum_member: the ordinal mints, out of range (high and
    // negative) and non-enum types answer nil
    let ec = reflect::type_of::<Color>();
    out.push(dump(reflect::Value::of_enum_member(ec, 0)!));
    out.push(dump(reflect::Value::of_enum_member(ec, 2)!));
    let m9 = "member-high=hit";
    if (reflect::Value::of_enum_member(ec, 3) == nil) { m9 = "member-high=nil"; }
    out.push(m9);
    let m10 = "member-neg=hit";
    if (reflect::Value::of_enum_member(ec, -1) == nil) { m10 = "member-neg=nil"; }
    out.push(m10);
    let m11 = "member-struct=hit";
    if (reflect::Value::of_enum_member(t, 0) == nil) { m11 = "member-struct=nil"; }
    out.push(m11);
    // member_count / member_name: the enum's declaration rows; the
    // name->ordinal loop rides them
    out.push(string::join(["members=", num(ec.member_count())]));
    out.push(string::join(["m0=", ec.member_name(0), ",m2=", ec.member_name(2)]));
    out.push(string::join(["m9=", num(ec.member_name(9).length())]));
    out.push(string::join(["pt-members=", num(t.member_count())]));
    // the loop: find "Green" by name, mint by the found ordinal
    let want = "Green";
    let found = 0 - 1;
    let i = 0;
    while (i < ec.member_count() && found == 0 - 1) {
        if (ec.member_name(i) == want) { found = i; }
        i = i + 1;
    }
    let m12 = "loop=miss";
    if (found == 1) { m12 = string::join(["loop=", dump(reflect::Value::of_enum_member(ec, found)!)]); }
    out.push(m12);
    return string::join(out);
}
"#;

#[test]
fn construction_doors_are_total_or_nil() {
    let out = probe(CONSTRUCTION_SRC, "main");
    assert_eq!(out, "Pt{x=i32:1,y=i32:2}get<Pt>=hitmissing=nilextra=nilmismatch=nilnonrecord=nil[i32:1,i32:2]array-elem=nilarray-type=nilmap{str:k=i32:1}map-key=nilmap-val=nilenum:Redenum:Bluemember-high=nilmember-neg=nilmember-struct=nilmembers=3m0=Red,m2=Bluem9=0pt-members=0loop=enum:Green", "the construction report: {out}");
}

// ---- of_option: the opt box's one mint ----

const OF_OPT_SRC: &str = r#"
offer function main() -> string {
    let out: [string] = [];
    // the full box: the payload kind is the elem's kind
    let full = reflect::Value::of_option(reflect::type_of::<?int32>(), reflect::Value::of::<int32>(5))!;
    out.push(dump(full));
    let fk = "kind=wrong";
    if (full.kind() == reflect::Kind::Optional) { fk = "kind=Optional"; }
    out.push(fk);
    let fn1 = "isnil=false";
    if (full.is_nil()) { fn1 = "isnil=true"; }
    out.push(fn1);
    out.push(string::join(["unwrap=", dump(full.unwrap()!)]));
    // the round trip: the box recovers as ?int32 itself
    let rt = full.get::<?int32>()!;
    let rth = "get<?i32>=wrong";
    if (rt! == 5) { rth = "get<?i32>=5"; }
    out.push(rth);
    // the empty box: nil in, ALWAYS out (the domain half)
    let empty = reflect::Value::of_option(reflect::type_of::<?int32>(), nil)!;
    out.push(dump(empty));
    let en1 = "isnil=false";
    if (empty.is_nil()) { en1 = "isnil=true"; }
    out.push(en1);
    // the ref payload
    out.push(dump(reflect::Value::of_option(reflect::type_of::<?string>(), reflect::Value::of::<string>("s"))!));
    // the refusals: a payload kind that misses the elem, a non-opt type
    let r1 = "payload=hit";
    if (reflect::Value::of_option(reflect::type_of::<?int32>(), reflect::Value::of::<string>("x")) == nil) { r1 = "payload=nil"; }
    out.push(r1);
    let r2 = "nonopt=hit";
    if (reflect::Value::of_option(reflect::type_of::<int32>(), reflect::Value::of::<int32>(5)) == nil) { r2 = "nonopt=nil"; }
    out.push(r2);
    return string::join(out);
}
"#;

#[test]
fn of_option_mints_the_opt_box_and_refuses_non_opts() {
    let out = probe(OF_OPT_SRC, "main");
    assert_eq!(out, "opt:i32:5kind=Optionalisnil=falseunwrap=i32:5get<?i32>=5opt:nilisnil=trueopt:str:spayload=nilnonopt=nil", "the of_option report: {out}");
}

// ---- get::<T>'s interface half: declaration is the truth ----

const GET_IFACE_SRC: &str = r#"
export interface Shape { function area(self) -> int32; }
export struct Circle implement Shape {
    public r: int32;
    public function new(r: int32) -> Circle { return Circle { r: r }; }
    public function area(self) -> int32 { return self.r * self.r; }
}

export struct Pt { public x: int32; }

// the never-boxed pair: W declares Mark and NOTHING in this program
// ever boxes a W as Mark — the declared-fill law keeps the row, so the
// reflect door answers all the same
export interface Mark { function tag(self) -> uint32; }
export struct W implement Mark {
    public n: uint32;
    public function new(n: uint32) -> W { return W { n: n }; }
    public function tag(self) -> uint32 { return self.n; }
}

// the generic instantiation: each substitution is a declared pair of
// its own
export interface Show<T> { function show(self) -> int32; }
export struct Holder<T> implement Show<T> {
    public v: T;
    public function of(v: T) -> Holder<T> { return Holder { v: v }; }
    public function show(self) -> int32 { return 1; }
}

offer function main() -> string {
    let out: [string] = [];
    // declared: the interface half widens by declaration, and the
    // widened value dispatches (CallI)
    let v = reflect::Value::of::<Circle>(Circle::new(3));
    let s = v.get::<Shape>()!;
    out.push(string::join(["area=", num(s.area())]));
    // undeclared: Pt names no interface, the door answers nil
    let un = "get<Shape>=hit";
    if (reflect::Value::of::<Pt>(Pt { x: 1 }).get::<Shape>() == nil) { un = "get<Shape>=nil"; }
    out.push(un);
    // the never-boxed declaration pair: the row is there, the door
    // widens, CallI runs
    let m = reflect::Value::of::<W>(W::new(7)).get::<Mark>()!;
    out.push(string::join(["tag=", num(m.tag() as int32)]));
    // the generic instantiation: Holder<int32> declares Show<int32> (its
    // own pair) and NOT Show<string>
    let h = reflect::Value::of::<Holder<int32>>(Holder::<int32>::of(5));
    let gh = "get<Show<i32>>=nil";
    if (h.get::<Show<int32>>() != nil) { gh = "get<Show<i32>>=hit"; }
    out.push(gh);
    let gs = "get<Show<str>>=hit";
    if (h.get::<Show<string>>() == nil) { gs = "get<Show<str>>=nil"; }
    out.push(gs);
    return string::join(out);
}
"#;

#[test]
fn the_interface_half_answers_by_declaration() {
    let out = probe(GET_IFACE_SRC, "main");
    assert_eq!(
        out, "area=9get<Shape>=niltag=7get<Show<i32>>=hitget<Show<str>>=nil",
        "the interface-half report: {out}"
    );
}

// ---- the concrete half through the seal, and the probe's rebirth
// pins (the scenarios deleted with 7e2f2d8d) ----

const SEAL_SRC: &str = r#"
export interface I { function m(self) -> int32; }
export interface J { function j(self) -> int32; }

// C names I and J; the boxing site crosses J only — the deleted
// `runtime_is_reads_the_declaration_not_the_fill`'s shape
export struct C implement I, J {
    public function new() -> C { return C { }; }
    public function m(self) -> int32 { return 1; }
    public function j(self) -> int32 { return 2; }
}

// the deleted `probe_answers_the_declared_conformance`'s shape: a
// declared conformer and a plain struct
export struct WI implement I { public v: int32;
    public function new(v: int32) -> WI { return WI { v: v }; }
    public function m(self) -> int32 { return 1; }
}
export struct Plain { public v: int32;
    public function new(v: int32) -> Plain { return Plain { v: v }; }
}

export struct Sq implement I { public e: int32;
    public function new(e: int32) -> Sq { return Sq { e: e }; }
    public function m(self) -> int32 { return 9; }
}

offer function main() -> string {
    let out: [string] = [];
    // strictly stronger than downcast: an interface-SEALED box answers
    // the concrete get (the seal resolves to the payload cell's exact
    // type), while the plain downcast — the seal's exact inversion —
    // refuses the same box
    let sealed: I = Sq::new(4);
    let boxed = reflect::Value::of::<I>(sealed);
    let thru = "get<Sq>=nil";
    if (boxed.get::<Sq>() != nil) { thru = "get<Sq>=hit"; }
    out.push(thru);
    let sq = boxed.get::<Sq>()!;
    let sqe = "e=wrong";
    if (sq.e == 4) { sqe = "e=4"; }
    out.push(sqe);
    let sealed2: I = Sq::new(4);
    let dc = "downcast<Sq>=hit";
    let raw: opaque = opaque(sealed2);
    if (opaque::downcast::<Sq>(raw) == nil) { dc = "downcast<Sq>=nil"; }
    out.push(dc);
    // the J->I probe rebirth: ask one interface of another on an
    // interface-sealed value — the answer is the declaration table's,
    // the old `c is I`'s true
    let cj: J = C::new();
    let c = reflect::Value::of::<J>(cj);
    let ji = "get<I>=nil";
    if (c.get::<I>() != nil) { ji = "get<I>=hit"; }
    out.push(ji);
    out.push(string::join(["m=", num(c.get::<I>()!.m())]));
    // the conformance-probe rebirth: the declared conformer probes
    // true, the plain struct false
    let wi: I = WI::new(5);
    let wt = "WI=miss";
    if (reflect::Value::of::<I>(wi).get::<I>() != nil) { wt = "WI=hit"; }
    out.push(wt);
    let pn = "Plain=hit";
    if (reflect::Value::of::<Plain>(Plain::new(7)).get::<I>() == nil) { pn = "Plain=nil"; }
    out.push(pn);
    // the concrete miss: a different record's spelling answers nil
    let miss = "get<Sq>=hit";
    if (reflect::Value::of::<C>(C::new()).get::<Sq>() == nil) { miss = "get<Sq>=nil"; }
    out.push(miss);
    return string::join(out);
}
"#;

#[test]
fn the_seal_probe_answers_the_declaration_not_the_fill() {
    let out = probe(SEAL_SRC, "main");
    assert_eq!(
        out, "get<Sq>=hite=4downcast<Sq>=nilget<I>=hitm=1WI=hitPlain=nilget<Sq>=nil",
        "the seal-probe report: {out}"
    );
}

// ---- dispatch: the static half runs the declared row inline ----

const DISPATCH_SRC: &str = r#"
export struct Pt { public x: int32; }

// the test interface: one pair-shaped return (the walker's
// custom_result shape) and one cell-shaped arg
export interface Codec {
    function enc(x: int32) -> (uint32, boolean);
    function name(s: string) -> string;
}

// MyCodec NEVER statically crosses Codec — the declared-fill law
// keeps the rows, dispatch runs them
export struct MyCodec implement Codec {
    public function new() -> MyCodec { return MyCodec { }; }
    public function enc(x: int32) -> (uint32, boolean) { return (x as uint32, x > 0); }
    public function name(s: string) -> string { return string::join(["n:", s]); }
}

offer function main() -> string {
    let out: [string] = [];
    let t = reflect::Value::of::<MyCodec>(MyCodec::new()).type_of();
    let iface = reflect::type_of::<Codec>();
    // the undeclared answer: a type that names no Codec row — nil, and
    // the reader is untouched
    let un = "undeclared=hit";
    if (reflect::Value::of::<Pt>(Pt { x: 1 }).type_of().dispatch(iface, 0, []) == nil) { un = "undeclared=nil"; }
    out.push(un);
    // method 0 (enc): the prim arg packs as [reflect::Value]; the result seals
    // honestly under the method's return type — the (uint32, boolean) pair
    // record
    let d = t.dispatch(iface, 0, [reflect::Value::of::<int32>(7)])!;
    out.push(string::join(["ret=", d.type_of().name()]));
    out.push(string::join(["fields=", num(d.type_of().field_count())]));
    out.push(string::join(["f0=", d.type_of().field_name(0), "=", dump(d.field(0)!)]));
    out.push(string::join(["f1=", d.type_of().field_name(1), "=", dump(d.field(1)!)]));
    // method 1 (name): the cell arg (a str) and the cell return
    let n = t.dispatch(iface, 1, [reflect::Value::of::<string>("rut")])!;
    out.push(string::join(["name=", dump(n)]));
    // the pair's payload/err halves split apart (the walker's
    // custom_result read)
    let payload = d.field(0)!.get::<uint32>()!;
    let err = d.field(1)!.get::<boolean>()!;
    let p1 = "payload=wrong";
    if (payload == 7) { p1 = "payload=7"; }
    out.push(p1);
    let e1 = "err=false";
    if (err) { e1 = "err=true"; }
    out.push(e1);
    return string::join(out);
}
"#;

#[test]
fn dispatch_runs_the_declared_static_inline() {
    let out = probe(DISPATCH_SRC, "main");
    assert_eq!(out, "undeclared=nilret=(uint32, boolean)fields=2f0=0=u32:7f1=1=bool:truename=str:n:rutpayload=7err=true", "the dispatch report: {out}");
}

// ---- reflect::type_of feeds construction; a used package's struct is
// reflected by its consumer ----

const DEP_SRC: &str = r#"
export struct Token {
    public id: int32;
    public tag: string;
    public function mint(id: int32, tag: string) -> Token { return Token { id: id, tag: tag }; }
}

export struct Pair<A, B> {
    public l: A;
    public r: B;
    public function of(l: A, r: B) -> Pair<A, B> { return Pair { l: l, r: r }; }
}

export interface Start { function begin() -> int32; }
export struct Widget implement Start {
    public w: int32;
    public function new(w: int32) -> Widget { return Widget { w: w }; }
    public function begin() -> int32 { return 42; }
}
"#;

const CROSS_SRC: &str = r#"
import { Token, Pair, Start, Widget } from "probe_dep";

offer function main() -> string {
    let out: [string] = [];
    // the used package's struct, reflected by its consumer
    let tok = Token::mint(3, "ok");
    let v = reflect::Value::of::<Token>(tok);
    out.push(string::join(["kind=", v.type_of().name()]));
    out.push(string::join(["id=", dump(v.field(0)!)]));
    out.push(string::join(["tag=", dump(v.field(1)!)]));
    // reflect::type_of feeds construction directly (the used type's handle
    // builds a whole new value)
    let built = reflect::Value::of_struct(v.type_of(), [reflect::Value::of::<int32>(8), reflect::Value::of::<string>("new")])!;
    out.push(dump(built));
    let back = "get<Token>=nil";
    if (built.get::<Token>() != nil) { back = "get<Token>=hit"; }
    out.push(back);
    // the generic instantiation's own handle — reflect::type_of spells it
    // directly and feeds of_struct (the reflect::type_of x construction
    // crossing)
    let p = Pair::<int32, string>::of(1, "b");
    let pt = reflect::type_of::<Pair<int32, string>>();
    out.push(string::join(["pair=", pt.name()]));
    let peq = "eq=false";
    if (pt.equals(reflect::Value::of::<Pair<int32, string>>(p).type_of())) { peq = "eq=true"; }
    out.push(peq);
    out.push(dump(reflect::Value::of_struct(pt, [reflect::Value::of::<int32>(2), reflect::Value::of::<string>("c")])!));
    // the dep's declared pair answers the interface half in the
    // consumer too (the cross-package declared fill)
    let w = reflect::Value::of::<Widget>(Widget::new(5));
    let s = w.get::<Start>()!;
    out.push(string::join(["begin=", num(s.begin())]));
    // and dispatch runs the dep's static method from the consumer
    let d = w.type_of().dispatch(reflect::type_of::<Start>(), 0, [])!;
    out.push(string::join(["dispatch=", dump(d)]));
    return string::join(out);
}
"#;

#[test]
fn type_of_feeds_construction_across_the_package_line() {
    let out = probe_world(CROSS_SRC, DEP_SRC, "main");
    assert_eq!(out, "kind=Tokenid=i32:3tag=str:okToken{id=i32:8,tag=str:new}get<Token>=hitpair=Pair<int32, string>eq=truePair<int32, string>{l=i32:2,r=str:c}begin=42dispatch=i32:42", "the cross-package report: {out}");
}
