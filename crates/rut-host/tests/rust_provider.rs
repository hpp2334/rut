//! In-process Rust provider API: shared RowSpec/shape/descriptor derivation,
//! sync/async/generic rows, value conversions, panic confinement, opaque
//! payload mint/downcast/refcount/drop and future cancel/poll behavior.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use rut_abi::packet::{
    PacketHeader, ProviderResultStatus, RutPacketStatus, TrapKind, PACKET_HEADER_BYTES,
};
use rut_abi::provider::{encode_descriptor, host_binding_id, DescriptorRow, ProviderKind, RowSpec};
use rut_abi::shape::{
    Shape, TY_BYTES, TY_INT32, TY_INT64, TY_NIL, TY_OPAQUE, TY_STRING, TY_UINT32,
};
use rut_host::rust::{
    cancel_future, poll_future, RustFuture, RustPoll, RustProvider, RustRow, RustWake,
};
use rut_host::{
    EngineDemand, EngineInput, HostArgs, HostOpaque, HostRet, HostShape, HostValue,
    ProviderAsyncPoll, ProviderAsyncStart, ProviderDriver, ProviderFactory, ProviderInstance,
    ProviderLoadInfo, ProviderOutcome, ProviderPolicy, ProviderRecord, RutArrayHandle,
    RutBytesHandle, RutMapHandle, RutStringHandle, Trap,
};

fn row<'a>(provider: &'a RustProvider, leaf: &str) -> &'a RustRow {
    provider
        .rows()
        .iter()
        .find(|row| row.leaf() == leaf)
        .unwrap_or_else(|| panic!("missing row {leaf}"))
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}

struct ReadyFuture {
    value: Option<Result<HostValue, Trap>>,
}

impl ReadyFuture {
    fn ok(value: HostValue) -> ReadyFuture {
        ReadyFuture {
            value: Some(Ok(value)),
        }
    }
}

impl RustFuture for ReadyFuture {
    fn poll(&mut self, _wake: &RustWake) -> RustPoll {
        RustPoll::Ready(self.value.take().expect("polled after completion"))
    }

    fn cancel(&mut self) {}
}

struct PendingFuture {
    wakeable: bool,
    polls: Arc<AtomicUsize>,
    saved_wake: Arc<Mutex<Option<RustWake>>>,
}

impl RustFuture for PendingFuture {
    fn poll(&mut self, wake: &RustWake) -> RustPoll {
        self.polls.fetch_add(1, Ordering::SeqCst);
        *self.saved_wake.lock().unwrap() = Some(wake.clone());
        RustPoll::Pending {
            wakeable: self.wakeable,
        }
    }

    fn cancel(&mut self) {}
}

struct CancelFuture {
    cancellations: Arc<AtomicUsize>,
    cancelled: Arc<AtomicBool>,
}

impl RustFuture for CancelFuture {
    fn poll(&mut self, _wake: &RustWake) -> RustPoll {
        RustPoll::Pending { wakeable: false }
    }

    fn cancel(&mut self) {
        if !self.cancelled.swap(true, Ordering::SeqCst) {
            self.cancellations.fetch_add(1, Ordering::SeqCst);
        }
    }
}

struct CancelledFuture;

impl RustFuture for CancelledFuture {
    fn poll(&mut self, _wake: &RustWake) -> RustPoll {
        RustPoll::Cancelled
    }

    fn cancel(&mut self) {}
}

struct PollPanicFuture;

impl RustFuture for PollPanicFuture {
    fn poll(&mut self, _wake: &RustWake) -> RustPoll {
        panic!("poll boom")
    }

    fn cancel(&mut self) {}
}

struct CancelPanicFuture;

impl RustFuture for CancelPanicFuture {
    fn poll(&mut self, _wake: &RustWake) -> RustPoll {
        RustPoll::Pending { wakeable: false }
    }

    fn cancel(&mut self) {
        panic!("cancel boom")
    }
}

#[test]
fn sync_rows_derive_shared_row_spec_hash_and_descriptor() {
    let provider = RustProvider::new("myhost")
        .sync_row::<(i32, RutStringHandle), RutStringHandle, _>("index.rut", "echo", |(n, s)| {
            Ok(RutStringHandle::from(format!("{}:{n}", s.as_str())))
        })
        .sync_row::<(), u32, _>("net/index.rut", "count", |()| Ok(7))
        .build()
        .expect("valid provider");

    assert_eq!(provider.package_name(), "myhost");
    assert_eq!(provider.rows().len(), 2);

    let echo = &provider.rows()[0];
    assert_eq!(echo.module_path(), "index.rut");
    assert_eq!(echo.leaf(), "echo");
    assert_eq!(echo.type_params(), 0);
    assert_eq!(
        echo.params(),
        &[Shape::elem(TY_INT32), Shape::elem(TY_STRING)]
    );
    assert_eq!(echo.ret(), Shape::elem(TY_STRING));
    assert!(!echo.is_async());
    let expected_hash = rut_abi::provider::row_hash(&RowSpec {
        package_name: "myhost",
        module_path: "index.rut",
        leaf: "echo",
        type_params: 0,
        params: &[Shape::elem(TY_INT32), Shape::elem(TY_STRING)],
        ret: Shape::elem(TY_STRING),
        is_async: false,
    });
    assert_eq!(echo.row_hash(), expected_hash);

    let count = &provider.rows()[1];
    assert_eq!(count.module_path(), "net/index.rut");
    assert_eq!(count.leaf(), "count");
    assert!(count.params().is_empty());
    assert_eq!(count.ret(), Shape::elem(TY_UINT32));

    let descriptor = provider.descriptor();
    assert_eq!(u32_at(descriptor, 0), 1);
    let pkg_len = u32_at(descriptor, 4) as usize;
    assert_eq!(&descriptor[8..8 + pkg_len], b"myhost");
    assert_eq!(u32_at(descriptor, 8 + pkg_len), 2);
}

#[test]
fn sync_row_call_decodes_typed_arguments_and_returns_host_values() {
    let provider = RustProvider::new("myhost")
        .sync_row::<(i32,), i32, _>("index.rut", "ping", |(x,)| Ok(x + 1))
        .sync_row::<((i32, i64),), (i32, i64), _>("index.rut", "swap", |((a, b),)| {
            Ok((b as i32, a as i64))
        })
        .sync_row::<(Option<RutStringHandle>,), Option<RutStringHandle>, _>(
            "index.rut",
            "upper",
            |(s,)| Ok(s.map(|s| RutStringHandle::from(s.as_str().to_uppercase()))),
        )
        .sync_row::<(RutBytesHandle,), RutBytesHandle, _>("index.rut", "bytes", |(b,)| Ok(b))
        .sync_row::<(), (), _>("index.rut", "unit", |()| Ok(()))
        .build()
        .unwrap();

    assert!(matches!(
        row(&provider, "ping")
            .call(vec![HostValue::Int32(41)])
            .unwrap(),
        HostValue::Int32(42)
    ));

    let swap = row(&provider, "swap");
    assert_eq!(
        swap.params(),
        &[Shape::tuple(&[
            Shape::elem(TY_INT32),
            Shape::elem(TY_INT64)
        ])]
    );
    assert_eq!(
        swap.ret(),
        Shape::tuple(&[Shape::elem(TY_INT32), Shape::elem(TY_INT64)])
    );
    let swapped = swap
        .call(vec![HostValue::Tuple(vec![
            HostValue::Int32(3),
            HostValue::Int64(9),
        ])])
        .unwrap();
    assert!(matches!(
        swapped,
        HostValue::Tuple(ref items)
            if matches!(items.as_slice(), [HostValue::Int32(9), HostValue::Int64(3)])
    ));

    let upper = row(&provider, "upper");
    let some = upper
        .call(vec![HostValue::Option(Some(Box::new(HostValue::String(
            RutStringHandle::from("hi"),
        ))))])
        .unwrap();
    assert!(
        matches!(some, HostValue::Option(Some(ref v)) if matches!(**v, HostValue::String(ref s) if s.as_str() == "HI"))
    );
    let none = upper.call(vec![HostValue::Option(None)]).unwrap();
    assert!(matches!(none, HostValue::Option(None)));

    assert!(matches!(
        row(&provider, "bytes")
            .call(vec![HostValue::Bytes(RutBytesHandle::from(vec![1, 2, 3]))])
            .unwrap(),
        HostValue::Bytes(ref b) if b.as_slice() == [1, 2, 3]
    ));
    assert!(matches!(
        row(&provider, "unit").call(vec![]).unwrap(),
        HostValue::Nil
    ));
}

#[test]
fn array_and_map_rows_round_trip_handles() {
    let provider = RustProvider::new("myhost")
        .sync_row::<(RutArrayHandle<i32>,), i32, _>("index.rut", "sum", |(xs,)| {
            Ok(xs.iter().sum())
        })
        .sync_row::<(), RutMapHandle<RutStringHandle, i32>, _>("index.rut", "labels", |()| {
            Ok(RutMapHandle::from_entries(vec![
                (RutStringHandle::from("a"), 1),
                (RutStringHandle::from("b"), 2),
            ]))
        })
        .sync_row::<(
            RutMapHandle<RutStringHandle, RutArrayHandle<i32>>,
        ), RutArrayHandle<RutStringHandle>, _>("index.rut", "keys", |(m,)| {
            Ok(m.iter().map(|(k, _)| k).collect::<RutArrayHandle<_>>())
        })
        .build()
        .unwrap();

    let sum = row(&provider, "sum");
    assert_eq!(sum.params(), &[Shape::array(Shape::elem(TY_INT32))]);
    let out = sum
        .call(vec![HostValue::Array(RutArrayHandle::from_vec(vec![
            HostValue::Int32(1),
            HostValue::Int32(2),
            HostValue::Int32(4),
        ]))])
        .unwrap();
    assert_eq!(out, HostValue::Int32(7));

    let labels = row(&provider, "labels");
    assert_eq!(
        labels.ret(),
        Shape::map(Shape::elem(TY_STRING), Shape::elem(TY_INT32))
    );
    match labels.call(vec![]).unwrap() {
        HostValue::Map(m) => {
            assert_eq!(m.len(), 2);
            assert_eq!(
                m.get(&HostValue::String(RutStringHandle::from("b"))),
                Some(HostValue::Int32(2))
            );
        }
        other => panic!("expected map, got {other:?}"),
    }

    let keys = row(&provider, "keys");
    assert_eq!(
        keys.params(),
        &[Shape::map(
            Shape::elem(TY_STRING),
            Shape::array(Shape::elem(TY_INT32))
        )]
    );
    let out = keys
        .call(vec![HostValue::Map(RutMapHandle::from_entries(vec![(
            HostValue::String(RutStringHandle::from("k")),
            HostValue::Array(RutArrayHandle::from_vec(vec![HostValue::Int32(3)])),
        )]))])
        .unwrap();
    match out {
        HostValue::Array(items) => {
            assert_eq!(items.len(), 1);
            assert!(matches!(items.get(0).unwrap(), HostValue::String(s) if s.as_str() == "k"));
        }
        other => panic!("expected array, got {other:?}"),
    }
}

#[test]
fn generic_rows_record_type_params_and_prepend_u32_shapes() {
    let provider = RustProvider::new("myhost")
        .sync_generic::<(u32, i32), i32, _>("net/index.rut", "pick", 1, |(tid, x)| {
            Ok(tid as i32 + x)
        })
        .async_generic::<(u32, u32, RutStringHandle), RutStringHandle, _>(
            "net/index.rut",
            "a_pick",
            2,
            |(_t0, _t1, s)| Box::new(ReadyFuture::ok(HostValue::String(s))),
        )
        .build()
        .unwrap();

    let pick = row(&provider, "pick");
    assert_eq!(pick.type_params(), 1);
    assert_eq!(
        pick.params(),
        &[Shape::elem(TY_UINT32), Shape::elem(TY_INT32)]
    );
    assert_eq!(pick.ret(), Shape::elem(TY_INT32));
    assert!(!pick.is_async());
    let expected = rut_abi::provider::row_hash(&RowSpec {
        package_name: "myhost",
        module_path: "net/index.rut",
        leaf: "pick",
        type_params: 1,
        params: &[Shape::elem(TY_UINT32), Shape::elem(TY_INT32)],
        ret: Shape::elem(TY_INT32),
        is_async: false,
    });
    assert_eq!(pick.row_hash(), expected);
    assert!(matches!(
        pick.call(vec![HostValue::Uint32(70), HostValue::Int32(7)])
            .unwrap(),
        HostValue::Int32(77)
    ));

    let a_pick = row(&provider, "a_pick");
    assert_eq!(a_pick.type_params(), 2);
    assert_eq!(
        a_pick.params(),
        &[
            Shape::elem(TY_UINT32),
            Shape::elem(TY_UINT32),
            Shape::elem(TY_STRING)
        ]
    );
    assert_eq!(a_pick.ret(), Shape::elem(TY_STRING));
    assert!(a_pick.is_async());
    let expected = rut_abi::provider::row_hash(&RowSpec {
        package_name: "myhost",
        module_path: "net/index.rut",
        leaf: "a_pick",
        type_params: 2,
        params: &[
            Shape::elem(TY_UINT32),
            Shape::elem(TY_UINT32),
            Shape::elem(TY_STRING),
        ],
        ret: Shape::elem(TY_STRING),
        is_async: true,
    });
    assert_eq!(a_pick.row_hash(), expected);

    // generic rows must spell the leading u32 type-id arguments
    let err = RustProvider::new("myhost")
        .sync_generic::<(i32,), i32, _>("index.rut", "bad", 1, |(x,)| Ok(x))
        .build()
        .err()
        .unwrap();
    assert!(err.0.contains("TY_UINT32"), "{err:?}");
}

#[test]
fn builder_rejects_duplicates_bad_names_and_async_tuple_answer() {
    let duplicate = RustProvider::new("myhost")
        .sync_row::<(), (), _>("index.rut", "same", |()| Ok(()))
        .sync_row::<(), (), _>("index.rut", "same", |()| Ok(()))
        .build();
    assert!(duplicate.is_err());

    let empty_pkg = RustProvider::new("").build();
    assert!(empty_pkg.is_err());

    let bad_module = RustProvider::new("myhost")
        .sync_row::<(), (), _>("/index.rut", "bad", |()| Ok(()))
        .build();
    assert!(bad_module.is_err());

    let tuple_async = RustProvider::new("myhost")
        .async_row::<(), (i32, i64), _>("index.rut", "pair", |()| {
            Box::new(ReadyFuture::ok(HostValue::Nil))
        })
        .build();
    assert!(tuple_async.is_err());
}

#[test]
fn shape_conversions_and_shape_mismatch_errors() {
    assert_eq!(<i32 as HostShape>::host_shape(), Shape::elem(TY_INT32));
    assert_eq!(
        <RutStringHandle as HostShape>::host_shape(),
        Shape::elem(TY_STRING)
    );
    assert_eq!(
        <RutBytesHandle as HostShape>::host_shape(),
        Shape::elem(TY_BYTES)
    );
    assert_eq!(
        <RutArrayHandle<i32> as HostShape>::host_shape(),
        Shape::array(Shape::elem(TY_INT32))
    );
    assert_eq!(
        <RutMapHandle<RutStringHandle, i32> as HostShape>::host_shape(),
        Shape::map(Shape::elem(TY_STRING), Shape::elem(TY_INT32))
    );
    assert_eq!(
        <Option<RutArrayHandle<RutStringHandle>> as HostShape>::host_shape(),
        Shape::opt(Shape::array(Shape::elem(TY_STRING)))
    );
    assert_eq!(
        <HostOpaque as HostShape>::host_shape(),
        Shape::elem(TY_OPAQUE)
    );
    assert_eq!(<() as HostShape>::host_shape(), Shape::elem(TY_NIL));
    assert_eq!(
        <Option<u32> as HostShape>::host_shape(),
        Shape::opt(Shape::elem(TY_UINT32))
    );
    assert_eq!(
        <(i32, RutStringHandle) as HostShape>::host_shape(),
        Shape::tuple(&[Shape::elem(TY_INT32), Shape::elem(TY_STRING)])
    );
    assert_eq!(
        <Option<(i32, i64)> as HostShape>::host_shape(),
        Shape::opt(Shape::tuple(&[
            Shape::elem(TY_INT32),
            Shape::elem(TY_INT64)
        ]))
    );
    assert_eq!(
        <(i32, RutStringHandle) as HostShape>::host_param_shapes(),
        vec![Shape::elem(TY_INT32), Shape::elem(TY_STRING)]
    );
    assert_eq!(
        <((i32, i64),) as HostShape>::host_param_shapes(),
        vec![Shape::tuple(&[
            Shape::elem(TY_INT32),
            Shape::elem(TY_INT64)
        ])]
    );
    assert_eq!(<() as HostShape>::host_param_shapes(), Vec::<Shape>::new());

    let args = <(i32, RutStringHandle) as HostArgs>::from_host_values(vec![
        HostValue::Int32(4),
        HostValue::String(RutStringHandle::from("x")),
    ])
    .unwrap();
    assert_eq!((args.0, args.1.as_str()), (4, "x"));

    let nested = <((i32, i64),) as HostArgs>::from_host_values(vec![HostValue::Tuple(vec![
        HostValue::Int32(2),
        HostValue::Int64(3),
    ])])
    .unwrap();
    assert_eq!(nested, ((2, 3),));

    let opt = <Option<(i32, i64)> as HostArgs>::from_host_values(vec![HostValue::Option(Some(
        Box::new(HostValue::Tuple(vec![
            HostValue::Int32(1),
            HostValue::Int64(2),
        ])),
    ))])
    .unwrap();
    assert_eq!(opt, Some((1, 2)));

    let range_err = <(u8,) as HostArgs>::from_host_values(vec![HostValue::Int32(300)]).unwrap_err();
    assert_eq!(range_err.kind, TrapKind::Invalid);
    let type_err =
        <(RutStringHandle,) as HostArgs>::from_host_values(vec![HostValue::Int32(1)]).unwrap_err();
    assert_eq!(type_err.kind, TrapKind::Invalid);
    let arity_err =
        <(i32,) as HostArgs>::from_host_values(vec![HostValue::Int32(1), HostValue::Int32(2)])
            .unwrap_err();
    assert_eq!(arity_err.kind, TrapKind::Invalid);

    assert!(matches!(
        <i32 as HostRet>::into_host_value(5).unwrap(),
        HostValue::Int32(5)
    ));
    assert!(matches!(
        <() as HostRet>::into_host_value(()).unwrap(),
        HostValue::Nil
    ));
    assert!(matches!(
        <(i32, RutStringHandle) as HostRet>::into_host_value((5, RutStringHandle::from("a"))).unwrap(),
        HostValue::Tuple(ref items)
            if matches!(items.as_slice(), [HostValue::Int32(5), HostValue::String(s)] if s.as_str() == "a")
    ));
    assert!(matches!(
        <Option<RutStringHandle> as HostRet>::into_host_value(Some(RutStringHandle::from("x"))).unwrap(),
        HostValue::Option(Some(ref v)) if matches!(**v, HostValue::String(ref s) if s.as_str() == "x")
    ));

    let provider = RustProvider::new("myhost")
        .sync_row::<(i32,), i32, _>("index.rut", "ping", |(x,)| Ok(x))
        .async_row::<(i32,), i32, _>("index.rut", "a", |(x,)| {
            Box::new(ReadyFuture::ok(HostValue::Int32(x)))
        })
        .build()
        .unwrap();
    let mismatch = row(&provider, "ping")
        .call(vec![HostValue::String(RutStringHandle::from("no"))])
        .unwrap_err();
    assert_eq!(mismatch.kind, TrapKind::Invalid);
    let async_as_sync = row(&provider, "a")
        .call(vec![HostValue::Int32(1)])
        .unwrap_err();
    assert_eq!(async_as_sync.kind, TrapKind::Invalid);
    let sync_as_async = row(&provider, "ping")
        .start(vec![HostValue::Int32(1)])
        .err()
        .expect("sync row as async");
    assert_eq!(sync_as_async.kind, TrapKind::Invalid);
}

#[test]
fn handler_trap_preserves_fields_and_sync_panic_is_confined() {
    let provider = RustProvider::new("myhost")
        .sync_row::<(i32,), i32, _>("index.rut", "fail", |(x,)| {
            Err(Trap {
                kind: TrapKind::Overflow,
                message: format!("boom {x}"),
                site: Some(rut_host::TrapSite {
                    module: "mod".into(),
                    span_start: 3,
                    span_end: 9,
                    line: 1,
                    column: 2,
                }),
                frames: vec![rut_host::TrapFrame {
                    module: "mod".into(),
                    line: 3,
                    column: 4,
                }],
                truncated: true,
            })
        })
        .sync_row::<(i32,), i32, _>("index.rut", "panic", |_| panic!("sync boom"))
        .build()
        .unwrap();

    let trap = row(&provider, "fail")
        .call(vec![HostValue::Int32(8)])
        .unwrap_err();
    assert_eq!(trap.kind, TrapKind::Overflow);
    assert_eq!(trap.message, "boom 8");
    let site = trap.site.expect("site");
    assert_eq!(site.module, "mod");
    assert_eq!(site.span_start, 3);
    assert_eq!(site.span_end, 9);
    assert_eq!((site.line, site.column), (1, 2));
    assert_eq!(
        trap.frames,
        vec![rut_host::TrapFrame {
            module: "mod".into(),
            line: 3,
            column: 4,
        }]
    );
    assert!(trap.truncated);

    let panic = row(&provider, "panic")
        .call(vec![HostValue::Int32(1)])
        .unwrap_err();
    assert_eq!(panic.kind, TrapKind::Panic);
    assert!(panic.message.contains("sync boom"), "{}", panic.message);
}

#[test]
fn async_rows_poll_wake_cancel_and_confine_panics() {
    let polls = Arc::new(AtomicUsize::new(0));
    let saved_wake: Arc<Mutex<Option<RustWake>>> = Arc::new(Mutex::new(None));
    let cancellations = Arc::new(AtomicUsize::new(0));
    let cancelled = Arc::new(AtomicBool::new(false));

    let pending_polls = polls.clone();
    let pending_wake = saved_wake.clone();
    let cancel_count = cancellations.clone();
    let cancel_flag = cancelled.clone();

    let provider = RustProvider::new("myhost")
        .async_row::<(i32,), i32, _>("index.rut", "ready", |(x,)| {
            Box::new(ReadyFuture::ok(HostValue::Int32(x + 1)))
        })
        .async_row::<(i32,), i32, _>("index.rut", "pending", move |_| {
            Box::new(PendingFuture {
                wakeable: true,
                polls: pending_polls.clone(),
                saved_wake: pending_wake.clone(),
            })
        })
        .async_row::<(i32,), i32, _>("index.rut", "pending_unwakeable", |_| {
            Box::new(PendingFuture {
                wakeable: false,
                polls: Arc::new(AtomicUsize::new(0)),
                saved_wake: Arc::new(Mutex::new(None)),
            })
        })
        .async_row::<(i32,), i32, _>("index.rut", "cancel_me", move |_| {
            Box::new(CancelFuture {
                cancellations: cancel_count.clone(),
                cancelled: cancel_flag.clone(),
            })
        })
        .async_row::<(i32,), i32, _>("index.rut", "cancelled", |_| Box::new(CancelledFuture))
        .async_row::<(i32,), i32, _>("index.rut", "start_panic", |_| panic!("start boom"))
        .async_row::<(i32,), i32, _>("index.rut", "poll_panic", |_| Box::new(PollPanicFuture))
        .async_row::<(i32,), i32, _>("index.rut", "cancel_panic", |_| Box::new(CancelPanicFuture))
        .async_row::<(i32,), i32, _>("index.rut", "future_trap", |_| {
            Box::new(ReadyFuture {
                value: Some(Err(Trap::new(TrapKind::DivByZero, "future trap"))),
            })
        })
        .build()
        .unwrap();

    let wakes = Arc::new(AtomicUsize::new(0));
    let wake_count = wakes.clone();
    let wake: RustWake = Arc::new(move || {
        wake_count.fetch_add(1, Ordering::SeqCst);
    });

    let ready = row(&provider, "ready");
    assert!(ready.is_async());
    let mut fut = ready.start(vec![HostValue::Int32(4)]).unwrap();
    match poll_future(fut.as_mut(), &wake) {
        RustPoll::Ready(Ok(HostValue::Int32(5))) => {}
        other => panic!("unexpected ready poll: {other:?}"),
    }

    let pending_row = row(&provider, "pending");
    let mut pending = pending_row.start(vec![HostValue::Int32(1)]).unwrap();
    match poll_future(pending.as_mut(), &wake) {
        RustPoll::Pending { wakeable: true } => {}
        other => panic!("unexpected pending poll: {other:?}"),
    }
    assert_eq!(polls.load(Ordering::SeqCst), 1);
    let stored = saved_wake.lock().unwrap().take().expect("wake stored");
    stored();
    assert_eq!(wakes.load(Ordering::SeqCst), 1);

    let unwakeable_row = row(&provider, "pending_unwakeable");
    let mut unwakeable = unwakeable_row.start(vec![HostValue::Int32(1)]).unwrap();
    assert!(matches!(
        poll_future(unwakeable.as_mut(), &wake),
        RustPoll::Pending { wakeable: false }
    ));

    let cancel_row = row(&provider, "cancel_me");
    let mut cancel_fut = cancel_row.start(vec![HostValue::Int32(1)]).unwrap();
    cancel_future(cancel_fut.as_mut()).unwrap();
    cancel_future(cancel_fut.as_mut()).unwrap();
    assert_eq!(cancellations.load(Ordering::SeqCst), 1);

    let cancelled_row = row(&provider, "cancelled");
    let mut cancelled_fut = cancelled_row.start(vec![HostValue::Int32(1)]).unwrap();
    assert!(matches!(
        poll_future(cancelled_fut.as_mut(), &wake),
        RustPoll::Cancelled
    ));

    let trap_row = row(&provider, "future_trap");
    let mut trap_fut = trap_row.start(vec![HostValue::Int32(1)]).unwrap();
    match poll_future(trap_fut.as_mut(), &wake) {
        RustPoll::Ready(Err(trap)) => {
            assert_eq!(trap.kind, TrapKind::DivByZero);
            assert_eq!(trap.message, "future trap");
        }
        other => panic!("unexpected trap poll: {other:?}"),
    }

    let start_panic = row(&provider, "start_panic")
        .start(vec![HostValue::Int32(1)])
        .err()
        .expect("handler panic");
    assert_eq!(start_panic.kind, TrapKind::Panic);
    assert!(
        start_panic.message.contains("start boom"),
        "{}",
        start_panic.message
    );

    let poll_panic_row = row(&provider, "poll_panic");
    let mut poll_panic = poll_panic_row.start(vec![HostValue::Int32(1)]).unwrap();
    match poll_future(poll_panic.as_mut(), &wake) {
        RustPoll::Ready(Err(trap)) => {
            assert_eq!(trap.kind, TrapKind::Panic);
            assert!(trap.message.contains("poll boom"), "{}", trap.message);
        }
        other => panic!("unexpected panic poll: {other:?}"),
    }

    let cancel_panic_row = row(&provider, "cancel_panic");
    let mut cancel_panic = cancel_panic_row.start(vec![HostValue::Int32(1)]).unwrap();
    let trap = cancel_future(cancel_panic.as_mut()).unwrap_err();
    assert_eq!(trap.kind, TrapKind::Panic);
    assert!(trap.message.contains("cancel boom"), "{}", trap.message);

    let bad_args = ready
        .start(vec![HostValue::String(RutStringHandle::from("no"))])
        .err()
        .expect("bad args");
    assert_eq!(bad_args.kind, TrapKind::Invalid);
}

struct Tracked {
    drops: Arc<AtomicUsize>,
}

impl Drop for Tracked {
    fn drop(&mut self) {
        self.drops.fetch_add(1, Ordering::SeqCst);
    }
}

#[test]
fn host_opaque_payload_mint_downcast_refcount_and_drop() {
    let drops = Arc::new(AtomicUsize::new(0));
    let token = HostOpaque::new(Tracked {
        drops: drops.clone(),
    });
    assert!(!token.is_nil());
    assert_ne!(token.handle().unwrap(), 0);
    assert_eq!(drops.load(Ordering::SeqCst), 0);

    let clone = token.clone();
    assert_eq!(clone.handle().unwrap(), token.handle().unwrap());
    assert_eq!(
        clone
            .downcast::<Tracked>()
            .unwrap()
            .drops
            .load(Ordering::SeqCst),
        0
    );
    assert_eq!(drops.load(Ordering::SeqCst), 0);

    let wrong = token.downcast::<i32>().unwrap_err();
    assert_eq!(wrong.kind, TrapKind::Invalid);

    drop(clone);
    assert_eq!(drops.load(Ordering::SeqCst), 0);
    drop(token);
    assert_eq!(drops.load(Ordering::SeqCst), 1);

    let typed = HostOpaque::new(7_i32);
    assert_eq!(*typed.downcast::<i32>().unwrap(), 7);
    assert_eq!(
        typed.downcast::<String>().unwrap_err().kind,
        TrapKind::Invalid
    );
    let other = HostOpaque::new(8_i32);
    assert_ne!(typed.handle().unwrap(), other.handle().unwrap());
    drop(typed);
    // Both payload entries share one opaque table/allocator; dropping one
    // leaves the other's entry and payload intact.
    assert_eq!(*other.downcast::<i32>().unwrap(), 8);
    drop(other);

    let nil = HostOpaque::nil();
    assert!(nil.is_nil());
    assert_eq!(nil.handle().unwrap(), 0);
    assert_eq!(nil.downcast::<i32>().unwrap_err().kind, TrapKind::Invalid);
    let nil2 = nil.clone();
    drop(nil2);
    drop(nil);
}

#[test]
fn opaque_values_cross_rust_rows_and_nil_faults_invalid() {
    let provider = RustProvider::new("myhost")
        .sync_row::<(), HostOpaque, _>("index.rut", "box_new", |()| Ok(HostOpaque::new(7_i32)))
        .sync_row::<(HostOpaque,), i32, _>("index.rut", "box_get", |(b,)| {
            let n = b.downcast::<i32>()?;
            Ok(*n)
        })
        .build()
        .unwrap();

    let box_new = row(&provider, "box_new");
    assert_eq!(box_new.ret(), Shape::elem(TY_OPAQUE));
    let made = box_new.call(vec![]).unwrap();
    match made {
        HostValue::Opaque(token) => {
            assert!(!token.is_nil());
            assert_eq!(*token.downcast::<i32>().unwrap(), 7);
            let box_get = row(&provider, "box_get");
            assert!(matches!(
                box_get.call(vec![HostValue::Opaque(token)]).unwrap(),
                HostValue::Int32(7)
            ));
        }
        other => panic!("expected opaque, got {other:?}"),
    }

    let box_get = row(&provider, "box_get");
    let nil_err = box_get
        .call(vec![HostValue::Opaque(HostOpaque::nil())])
        .unwrap_err();
    assert_eq!(nil_err.kind, TrapKind::Invalid);

    let args =
        <(HostOpaque,) as HostArgs>::from_host_values(vec![HostValue::Opaque(HostOpaque::nil())])
            .unwrap();
    assert!(args.0.is_nil());
    assert!(matches!(
        <HostOpaque as HostRet>::into_host_value(HostOpaque::nil()).unwrap(),
        HostValue::Opaque(o) if o.is_nil()
    ));
}

struct LocalOpaqueInstance {
    row_hash: u64,
    ret: Shape,
    opaque_drops: Arc<Mutex<Vec<u32>>>,
}

impl ProviderInstance for LocalOpaqueInstance {
    fn call(&mut self, row_hash: u64, _args: &[u8]) -> Result<ProviderOutcome, Trap> {
        if row_hash != self.row_hash {
            return Err(Trap::new(TrapKind::Invalid, "unknown row hash"));
        }
        Ok(ProviderOutcome {
            status: ProviderResultStatus::Ok as u32,
            refs: Vec::new(),
            payload: 1u32.to_le_bytes().to_vec(),
        })
    }

    fn call_async(
        &mut self,
        _row_hash: u64,
        _args: &[u8],
        _fut_id: u32,
    ) -> Result<ProviderAsyncStart, Trap> {
        Ok(ProviderAsyncStart::StartupFailed("unused".into()))
    }

    fn poll_async(&mut self, _fut_id: u32) -> Result<ProviderAsyncPoll, Trap> {
        Ok(ProviderAsyncPoll::Pending)
    }

    fn cancel_async(&mut self, _fut_id: u32) -> Result<(), Trap> {
        Ok(())
    }

    fn opaque_drop(&mut self, local: u32) -> Result<(), Trap> {
        self.opaque_drops.lock().unwrap().push(local);
        Ok(())
    }

    fn describe(&mut self) -> Result<Vec<u8>, Trap> {
        let row = DescriptorRow {
            row_hash: self.row_hash,
            type_params: 0,
            params: &[],
            ret: self.ret,
            is_async: false,
        };
        let mut buf = vec![0u8; 256];
        let n = encode_descriptor("p", &[row], &mut buf)
            .ok_or_else(|| Trap::new(TrapKind::Invalid, "descriptor encode"))?;
        buf.truncate(n);
        Ok(buf)
    }

    fn reset(&mut self) -> Result<(), Trap> {
        Ok(())
    }
}

struct LocalOpaqueFactory {
    row_hash: u64,
    ret: Shape,
    opaque_drops: Arc<Mutex<Vec<u32>>>,
}

impl ProviderFactory for LocalOpaqueFactory {
    fn create(&self, _info: &ProviderLoadInfo) -> Result<Box<dyn ProviderInstance>, Trap> {
        Ok(Box::new(LocalOpaqueInstance {
            row_hash: self.row_hash,
            ret: self.ret,
            opaque_drops: self.opaque_drops.clone(),
        }))
    }
}

struct ResetTracked {
    drops: Arc<AtomicUsize>,
}

impl Drop for ResetTracked {
    fn drop(&mut self) {
        self.drops.fetch_add(1, Ordering::SeqCst);
    }
}

#[test]
fn payload_entries_share_driver_table_and_reset_drains_once() {
    let drops = Arc::new(AtomicUsize::new(0));
    let token = HostOpaque::new(ResetTracked {
        drops: drops.clone(),
    });
    let payload_handle = token.handle().unwrap();
    assert_ne!(payload_handle, 0);
    assert!(!token.is_nil());
    assert_eq!(
        token
            .downcast::<ResetTracked>()
            .unwrap()
            .drops
            .load(Ordering::SeqCst),
        0
    );

    let package_hash = 0x1234_5678_9abc_def1u64;
    let artifact = vec![7u8, 8, 9];
    let artifact_sha256 = rut_host::sha256(&artifact);
    let ret = Shape::elem(TY_OPAQUE);
    let row_hash = rut_abi::provider::row_hash(&RowSpec {
        package_name: "p",
        module_path: "index.rut",
        leaf: "f",
        type_params: 0,
        params: &[],
        ret,
        is_async: false,
    });
    let binding_id = host_binding_id(package_hash, row_hash);
    let record = ProviderRecord {
        package_name: "p".into(),
        package_hash,
        kind: ProviderKind::Wasi,
        target: "wasm32-wasip3".into(),
        artifact_path: "host/wasi/wasm32-wasip3/p.wasm".into(),
        abi: 1,
        imports: Vec::new(),
        artifact_sha256,
        artifact_bytes: artifact,
    };
    let demand = EngineDemand {
        package_name: "p".into(),
        package_hash,
        module_path: "index.rut".into(),
        leaf: "f".into(),
        row_hash,
        binding_id,
        type_params: 0,
        params: Vec::new(),
        ret,
        is_async: false,
    };
    let input = EngineInput {
        module: Vec::new(),
        static_end: rut_abi::layout::STATIC_BASE,
        table_size: 2,
        offers: Vec::new(),
        demands: vec![demand],
        providers: vec![record],
        rust_declarations: Vec::new(),
    };
    let provider_drops = Arc::new(Mutex::new(Vec::new()));
    let mut driver = ProviderDriver::load_native(
        &input,
        ProviderPolicy::new(),
        Arc::new(LocalOpaqueFactory {
            row_hash,
            ret,
            opaque_drops: provider_drops.clone(),
        }),
    )
    .unwrap();

    let mut args = [0u8; PACKET_HEADER_BYTES];
    PacketHeader::new(RutPacketStatus::Ok, 0, 0)
        .encode(&mut args)
        .unwrap();
    let result_token = driver.handle_host_row(binding_id, args.to_vec()).unwrap();
    assert!(result_token > 0);
    let len = driver.host_result_len(result_token);
    assert!(len >= PACKET_HEADER_BYTES as i64);
    let mut packet = Vec::new();
    assert_eq!(
        driver.host_result_read(result_token, len as i32, &mut |bytes| {
            packet.extend_from_slice(bytes);
            true
        }),
        0
    );
    driver.host_result_release(result_token).unwrap();
    let header = PacketHeader::decode(&packet).unwrap();
    assert_eq!(header.opaque_ref_count, 1);
    let provider_local_global = u32::from_le_bytes(
        packet[PACKET_HEADER_BYTES..PACKET_HEADER_BYTES + 4]
            .try_into()
            .unwrap(),
    );
    assert_ne!(provider_local_global, 0);
    assert_ne!(
        provider_local_global, payload_handle,
        "payload and provider-local handles share one allocation sequence"
    );

    driver.ordered_reset().unwrap();
    assert_eq!(&*provider_drops.lock().unwrap(), &vec![1u32]);
    assert_eq!(
        drops.load(Ordering::SeqCst),
        1,
        "reset drops the payload entry once"
    );
    assert_eq!(token.handle().unwrap_err().kind, TrapKind::Invalid);
    let stale_payload = token.downcast::<ResetTracked>().err().expect("stale token");
    assert_eq!(stale_payload.kind, TrapKind::Invalid);
    drop(token);
    assert_eq!(
        drops.load(Ordering::SeqCst),
        1,
        "stale token drop is a generation-fenced no-op"
    );

    let drops2 = Arc::new(AtomicUsize::new(0));
    let fresh = HostOpaque::new(ResetTracked {
        drops: drops2.clone(),
    });
    assert_ne!(fresh.handle().unwrap(), 0);
    assert_eq!(
        fresh
            .downcast::<ResetTracked>()
            .unwrap()
            .drops
            .load(Ordering::SeqCst),
        0
    );
    let clone = fresh.clone();
    assert_eq!(clone.handle().unwrap(), fresh.handle().unwrap());
    drop(fresh);
    assert_eq!(drops2.load(Ordering::SeqCst), 0);
    drop(clone);
    assert_eq!(drops2.load(Ordering::SeqCst), 1);
}
