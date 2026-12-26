use super::*;
use super::{JsValueStore, ValueStoreInner};
use boa_engine::Source;
use boa_engine::context::HostHooks;
use boa_engine::error::{EngineError, RuntimeLimitError};
use boa_engine::object::builtins::JsArrayBuffer;
use std::rc::Rc;

struct LimitedBufferHooks(u64);

impl HostHooks for LimitedBufferHooks {
    fn max_buffer_size(&self, _context: &mut Context) -> u64 {
        self.0
    }
}

#[test]
fn array_buffer_deserialization_respects_max_buffer_size() {
    let hooks = Rc::new(LimitedBufferHooks(16));
    let mut context = Context::builder().host_hooks(hooks).build().unwrap();

    // Create an ArrayBuffer value store with 32 bytes (exceeds 16 byte limit)
    let payload = AlignedVec::from_slice(0, &[0x42; 32]);
    let store = JsValueStore::new(ValueStoreInner::ArrayBuffer(payload));

    let result = store.try_into_js(&mut context);
    assert!(result.is_err());
    let err_str = result.unwrap_err().to_string();
    assert!(
        err_str.contains("cannot allocate a buffer that exceeds the maximum buffer size"),
        "expected max buffer size RangeError, got: {err_str}"
    );
}

#[test]
fn array_buffer_deserialization_within_max_buffer_size() {
    let hooks = Rc::new(LimitedBufferHooks(16));
    let mut context = Context::builder().host_hooks(hooks).build().unwrap();

    let data = [1, 2, 3, 4, 5, 6, 7, 8];
    let payload = AlignedVec::from_slice(0, &data);
    let store = JsValueStore::new(ValueStoreInner::ArrayBuffer(payload));

    let result = store.try_into_js(&mut context).unwrap();
    let obj = result.as_object().unwrap();
    let ab = JsArrayBuffer::from_object(obj.clone()).unwrap();
    assert_eq!(ab.byte_length(), 8);
    assert_eq!(ab.data().unwrap().as_ref(), &data);
}

#[test]
fn array_buffer_roundtrip_clone() {
    let mut context = Context::default();

    let data = [10, 20, 30, 40, 50];
    let original = JsArrayBuffer::new(data.len(), &mut context).unwrap();
    original.data_mut().unwrap().copy_from_slice(&data);

    let js_val: JsValue = original.into();
    let store = JsValueStore::try_from_js(&js_val, &mut context, vec![]).unwrap();
    let cloned_val = store.try_into_js(&mut context).unwrap();

    let cloned_obj = cloned_val.as_object().unwrap();
    let cloned_ab = JsArrayBuffer::from_object(cloned_obj.clone()).unwrap();

    assert_eq!(cloned_ab.byte_length(), 5);
    assert_eq!(cloned_ab.data().unwrap().as_ref(), &data);
}

#[test]
fn empty_array_buffer_roundtrip() {
    let mut context = Context::default();

    let original = JsArrayBuffer::new(0, &mut context).unwrap();
    let js_val: JsValue = original.into();
    let store = JsValueStore::try_from_js(&js_val, &mut context, vec![]).unwrap();
    let cloned_val = store.try_into_js(&mut context).unwrap();

    let cloned_obj = cloned_val.as_object().unwrap();
    let cloned_ab = JsArrayBuffer::from_object(cloned_obj.clone()).unwrap();

    assert_eq!(cloned_ab.byte_length(), 0);
}

#[test]
fn replace_is_visible_to_existing_clones() {
    let store = JsValueStore::empty();
    let alias = store.clone();

    store.replace(ValueStoreInner::Array(vec![Some(alias.clone())]));

    assert!(matches!(alias.0.get(), Some(ValueStoreInner::Array(_))));
}

#[test]
#[should_panic(expected = "ValueStoreInner must be empty.")]
fn replace_panics_on_filled_store() {
    let store = JsValueStore::new(ValueStoreInner::Null);
    store.replace(ValueStoreInner::Undefined);
}

#[test]
fn deeply_nested_values_reach_the_recursion_limit() {
    for script in [
        "let v = []; for (let i = 0; i < 100_000; i++) v = [v]; v",
        "let v = {}; for (let i = 0; i < 100_000; i++) v = { v }; v",
        "let v = new Map(); for (let i = 0; i < 100_000; i++) v = new Map([[0, v]]); v",
        "let v = new Set(); for (let i = 0; i < 100_000; i++) v = new Set([v]); v",
    ] {
        let context = &mut Context::default();
        let value = context.eval(Source::from_bytes(script)).unwrap();
        let err = JsValueStore::try_from_js(&value, context, Vec::new()).unwrap_err();
        assert!(
            matches!(
                err.as_engine(),
                Some(EngineError::RuntimeLimit(RuntimeLimitError::Recursion))
            ),
            "unexpected error for `{script}`: {err}"
        );
    }
}
