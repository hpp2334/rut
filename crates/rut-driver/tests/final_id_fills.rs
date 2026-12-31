//! The ask lane's declared-pair fill: a generic row laid where a
//! consumer's ask met it must lay the declaring type's `(type ×
//! interface)` pairs too — the first `build_vtables` over those pairs
//! runs at the row's birth, not only in the later generic-body
//! emission (the final-id fill fix).
//!
//! Before the fix this world diagnosed:
//! ``declared `Box<str>` as `Has`, but the fill for member `id`
//! (slot 0) is missing — the fill and the declaration must agree``.

mod common;
use std::collections::BTreeMap;

use rut_driver::bundle::ModuleText;
use rut_driver::{Manifest, Pkg};

const UI_ROOT: &str = r#"
import * as inner from "./inner";

export { Maker, Box, Has } from "./inner";

export function use_maker<T>(v: T) -> inner::Box<T> {
    let m: Maker = Maker { seed: "x" };
    return m.make::<T>(v);
}
"#;

const UI_INNER: &str = r#"
export interface Has {
    function id(self) -> uint32;
}

export struct Maker {
    public(pkg) seed: string;
    public function make<T>(self, v: T) -> Box<T> {
        return Box { v: v };
    }
}

export struct Box<T> implement Has {
    v: T;
    public(pkg) function id(self) -> uint32 {
        return 7;
    }
}
"#;

const BIZ_ROOT: &str = r#"
import { use_maker, Box } from "ui";

export struct Holder {
    b: Box<string>;
}

offer function main() -> nil {
    let b = use_maker("x");
    return;
}
"#;

fn mod_source(file: &str, text: &str) -> ModuleText {
    ModuleText {
        text: text.to_string(),
        module_path: file.to_string(),
    }
}

#[test]
fn an_ask_laid_generic_row_fills_its_declared_pairs() {
    let ui = Pkg::builder("ui", UI_ROOT)
        .children(BTreeMap::from([(
            "inner.rut".to_string(),
            mod_source("inner.rut", UI_INNER),
        )]))
        .manifest(Manifest::lib("ui", &[]))
        .build();
    let biz = Pkg::builder("biz", BIZ_ROOT)
        .manifest(Manifest::lib("biz", &["ui"]))
        .build();
    let c = rut_driver::Session::builder()
        .bundle(
            rut_driver::Bundle::builder()
                .pkg(ui)
                .pkg(biz)
                .root("biz")
                .build(),
        )
        .build()
        .compile()
        .expect("the world composes");
    assert!(
        common::GraphOutput::from_compiled(c.clone())
            .diags
            .is_empty(),
        "the ask-laid row fills Has: {:?}",
        common::GraphOutput::from_compiled(c.clone()).diags
    );
    assert!(
        common::GraphOutput::from_compiled(c.clone())
            .program
            .is_some(),
        "the crossing links"
    );
}
