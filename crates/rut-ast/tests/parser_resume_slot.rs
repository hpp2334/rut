//! The resume-slot law: a frame resumes from its own inbox — one verb,
//! the driver delivers and carries nothing, no frame verb takes a
//! result, a frame never feeds itself a `Done`.

fn parser_source(name: &str) -> String {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("src/parser")
        .join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

/// walk every `.rs` file under `src/parser/` (the frame subtree included)
fn walk_parser() -> Vec<(String, String)> {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("src")
        .join("parser");
    let mut out = Vec::new();
    let mut stack = vec![root];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap_or_else(|e| panic!("read {}: {e}", d.display())) {
            let p = e.expect("dir entry").path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|x| x == "rs") {
                let text = std::fs::read_to_string(&p)
                    .unwrap_or_else(|e| panic!("read {}: {e}", p.display()));
                out.push((p.display().to_string(), text));
            }
        }
    }
    out
}

#[test]
fn the_inbox_is_the_frames_resume_slot() {
    let frame = parser_source("frame/mod.rs");
    for shape in [
        "pub(crate) struct Inbox(",
        "Inbox::EMPTY",
        "pub(crate) fn step(&mut self, p: &mut Parser) -> Step {",
        "pub(crate) fn deliver(&mut self, d: Done) {",
        "unreachable!(\"a frame that yields no child receives no result\")",
    ] {
        assert!(frame.contains(shape), "frame/mod.rs missing `{shape}`");
    }
    assert_eq!(
        frame.matches("f.deliver(d)").count(),
        23,
        "one delivery arm per yielding frame kind"
    );
    assert!(
        !frame.contains("f.inbox"),
        "Frame::deliver reaches each frame through its own door, never the slot"
    );
    let inbox = &frame[frame.find("impl Inbox {").expect("Inbox impl")..];
    let deliver = &inbox[inbox
        .find("fn deliver(&mut self, d: Done) {")
        .expect("Inbox::deliver")..];
    assert!(
        deliver.contains("a popped result is delivered once"),
        "Inbox::deliver states the delivered-once relation: {deliver}"
    );
}

#[test]
fn no_frame_verb_takes_a_result() {
    for (path, src) in walk_parser() {
        for gone in ["absorb", "done: Option<Done>", "(p, Done::", "self.step(p)"] {
            assert!(
                !src.contains(gone),
                "{path} still carries the retired shape `{gone}`"
            );
        }
        for line in src.lines().filter(|l| l.contains("d: Done)")) {
            assert!(
                line.contains("fn deliver("),
                "{path}: a Done-parameter line belongs only to a deliver door: {line}"
            );
        }
        if path.contains("frame/") {
            assert!(
                !src.contains("pub(super) inbox") && !src.contains("pub(crate) inbox"),
                "{path}: the slot is a private field"
            );
        }
    }
}

#[test]
fn every_yielding_frame_owns_its_inbox() {
    const YIELDING: [&str; 23] = [
        "alias",
        "atom",
        "block",
        "const_",
        "enum_",
        "export",
        "expr",
        "function",
        "if_",
        "import",
        "interface",
        "lambda",
        "method",
        "module",
        "params",
        "pattern",
        "primitive",
        "stmt",
        "struct_",
        "surface",
        "type_",
        "type_body",
        "when",
    ];
    for name in YIELDING {
        let src = parser_source(&format!("frame/{name}.rs"));
        assert!(
            src.contains("inbox: Inbox,"),
            "frame/{name}.rs carries no private resume slot"
        );
        assert!(
            src.contains("Inbox::EMPTY"),
            "frame/{name}.rs never spells the fresh slot"
        );
        let deliver_at = src
            .find("pub(super) fn deliver(&mut self, d: Done)")
            .unwrap_or_else(|| panic!("frame/{name}.rs carries no deliver door"));
        let deliver = &src[deliver_at
            ..deliver_at
                + src[deliver_at..]
                    .find("\n    }\n")
                    .expect("frame deliver door closes")];
        assert!(
            deliver.contains("self.inbox.deliver(d)"),
            "frame/{name}.rs's deliver door writes only through Inbox::deliver"
        );
        assert_eq!(
            src.matches("pub(super) fn deliver(&mut self, d: Done)")
                .count(),
            1,
            "frame/{name}.rs carries exactly one deliver door"
        );
        let step_at = src
            .find("pub(crate) fn step(&mut self, p: &mut Parser) -> Step {")
            .expect("frame step");
        let step =
            &src[step_at..step_at + src[step_at..].find("\n    }\n").expect("frame step closes")];
        assert!(
            step.contains("self.inbox.take()"),
            "frame/{name}.rs's step begins at its inbox"
        );
    }
    for childless in ["recover.rs", "frame/fstring.rs"] {
        let src = parser_source(childless);
        assert!(
            !src.contains("Inbox") && !src.contains("self.inbox"),
            "{childless} yields no child: no resume-slot type, field or read"
        );
    }
}

#[test]
fn the_driver_carries_no_result() {
    let module = parser_source("mod.rs");
    let drive = &module[module
        .find("fn drive(&mut self, pre_items: Vec<ItemRef>) -> Handle<ModuleNode>")
        .expect("drive")..];
    assert!(drive.contains("let step = slot.frame.step(self);"));
    assert!(drive.contains("slot.frame.deliver(Done::Fenced(fenced));"));
    assert!(drive.contains(".deliver(d)"));
    assert!(!drive.contains("let mut inbox") && !drive.contains("done.take()"));
    assert!(
        !drive.contains("Option<Done>"),
        "the driver names no result slot of its own"
    );
    assert!(
        !drive.contains("a popped result is delivered once"),
        "the delivered-once sentence lives in Inbox::deliver, not the driver"
    );
}
