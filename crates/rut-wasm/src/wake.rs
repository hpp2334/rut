//! Browser wake bridge: the JS `set_wake(callback: (() => void) | null)`
//! callback is held in a thread-local slot keyed by engine id (outer
//! handle storage, never inside `Send + Sync` wasmi closures). Promise
//! resolution calls `notify(engine_id, generation)`; stale generations
//! are suppressed internally and the callback only ever schedules a
//! later `resume` (never synchronous reentry into the engine).

use std::cell::RefCell;
use std::collections::BTreeMap;

use js_sys::Function;
use wasm_bindgen::{JsCast, JsValue};

struct WakeSlot {
    generation: u64,
    callback: Option<Function>,
}

thread_local! {
    static WAKES: RefCell<BTreeMap<u64, WakeSlot>> = const { RefCell::new(BTreeMap::new()) };
}

/// Store the callback for this engine/generation; `None` clears it.
pub fn set_callback(engine_id: u64, generation: u64, value: Option<JsValue>) {
    let callback = match value {
        Some(v) if !v.is_null() && !v.is_undefined() => v.dyn_into::<Function>().ok(),
        _ => None,
    };
    WAKES.with(|map| {
        map.borrow_mut().insert(
            engine_id,
            WakeSlot {
                generation,
                callback,
            },
        );
    });
}

/// Update the current generation; stale callbacks carry the old one.
pub fn set_generation(engine_id: u64, generation: u64) {
    WAKES.with(|map| {
        let mut m = map.borrow_mut();
        match m.get_mut(&engine_id) {
            Some(slot) => slot.generation = generation,
            None => {
                m.insert(
                    engine_id,
                    WakeSlot {
                        generation,
                        callback: None,
                    },
                );
            }
        }
    });
}

/// Invoke the current generation's callback (outside the RefCell borrow).
pub fn notify(engine_id: u64, generation: u64) {
    let callback = WAKES.with(|map| {
        let m = map.borrow();
        m.get(&engine_id)
            .filter(|slot| slot.generation == generation)
            .and_then(|slot| slot.callback.clone())
    });
    if let Some(cb) = callback {
        let _ = cb.call0(&JsValue::NULL);
    }
}

pub fn remove_engine(engine_id: u64) {
    WAKES.with(|map| {
        map.borrow_mut().remove(&engine_id);
    });
}
