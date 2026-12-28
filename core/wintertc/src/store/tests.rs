use super::*;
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

    store.replace(ValueStoreInner::Array {
        items: vec![Some(alias.clone())],
        fields: Vec::new(),
    });

    assert!(matches!(alias.0.get(), Some(ValueStoreInner::Array { .. })));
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

/// Runs `script`, whose result is what `check` is called with after it has been cloned, once
/// directly and once by way of bytes.
fn check_clones(script: &str, check: &str) {
    let context = &mut Context::default();
    let value = context.eval(Source::from_bytes(script)).unwrap();
    let check = context.eval(Source::from_bytes(check)).unwrap();
    let store = JsValueStore::try_from_js(&value, context, Vec::new()).unwrap();
    let bytes = store.to_bytes().unwrap();
    let from_bytes = JsValueStore::from_bytes(&bytes).unwrap();
    for store in [store, from_bytes] {
        let clone = store.try_into_js(context).unwrap();
        let result = check
            .as_callable()
            .unwrap()
            .call(&JsValue::undefined(), &[clone], context)
            .unwrap();
        assert_eq!(result.as_boolean(), Some(true), "for `{script}`");
    }
    // Damaged data doesn't do any harm.
    for len in 0..bytes.len() {
        assert!(JsValueStore::from_bytes(&bytes[..len]).is_none());
    }
    for index in 0..bytes.len() {
        for byte in [0, 9, 12, 21, 0x7f, 0xff] {
            let mut bytes = bytes.clone();
            bytes[index] = byte;
            if let Some(store) = JsValueStore::from_bytes(&bytes) {
                drop(store.try_into_js(context));
            }
        }
    }
}

#[test]
fn values_survive_as_bytes() {
    check_clones(
        "({ a: [1, , -0, 1.5, -7, 2 ** 40], b: 'text', c: 'ä€\\ud800', d: null, e: undefined, f: true,
            g: -(2n ** 70n), h: new Date(5), i: /a+/gi, j: new Map([[{}, 'x']]), k: new Set([1, 'y']), l: NaN })",
        "(it) => it.a.length === 6 && !(1 in it.a) && Object.is(it.a[2], -0) && it.a[3] === 1.5 && it.a[4] === -7
            && it.a[5] === 2 ** 40 && it.b === 'text' && it.c === 'ä€\\ud800' && it.d === null && 'e' in it
            && it.e === undefined && it.f === true && it.g === -(2n ** 70n) && it.h.getTime() === 5
            && String(it.i) === '/a+/gi' && [...it.j.values()][0] === 'x' && it.k.has('y') && it.l !== it.l",
    );
    check_clones(
        "const it = { list: [] }; it.self = it; it.list.push(it.list, it); it",
        "(it) => it.self === it && it.list[0] === it.list && it.list[1] === it",
    );
}

#[test]
fn arrays_keep_other_properties() {
    check_clones(
        "const it = [1, , ,]; it.name = [2]; it[-1] = it; Object.defineProperty(it, 'hidden', { value: 1 }); it",
        "(it) => it.length === 3 && !(2 in it) && it.name[0] === 2 && it[-1] === it && !('hidden' in it)",
    );
    // Whatever prototypes have, the properties are those of the object.
    check_clones(
        "Object.defineProperty(Object.prototype, 'a', { set() { throw 1; }, get() { return 0; } }); ({ __proto__: null, a: 1 })",
        "(it) => Object.hasOwn(it, 'a') && it.a === 1",
    );
}

#[test]
fn views_keep_their_range() {
    check_clones(
        "const buffer = new Uint8Array([0, 1, 2, 3, 4, 5, 6]).buffer;
        [new Uint8Array(buffer, 2, 3), new Uint16Array(buffer, 2, 1), new DataView(buffer, 1, 4), buffer]",
        "([bytes, words, view, buffer]) => String(bytes) === '2,3,4' && words.length === 1 && words.byteOffset === 2
            && view.byteLength === 4 && view.getUint8(0) === 1
            && [bytes, words, view].every((it) => it.buffer === buffer)",
    );
}

#[test]
fn errors_and_primitive_objects_are_cloned() {
    check_clones(
        "class Own extends RangeError {}; const error = new Own('one', { cause: [new TypeError()] });
        error.extra = 1; [error, new Number(3), new String('s'), new Boolean(false), Object(5n)]",
        "([error, number, string, boolean, big]) => error instanceof RangeError && error.constructor === RangeError
            && error.message === 'one' && error.cause[0] instanceof TypeError
            && !Object.hasOwn(error.cause[0], 'message') && !('extra' in error) && !Object.keys(error).length
            && typeof number === 'object' && number + 1 === 4 && string.length === 1
            && boolean instanceof Boolean && boolean.valueOf() === false && big.valueOf() === 5n",
    );
}

#[test]
fn views_and_primitive_objects_cannot_refer_to_themselves() {
    // `[tag, …, reference to 0]`
    for bytes in [
        &[19, 1, 0, 0, 21, 0][..],
        &[18, 0, 0, 21, 0],
        &[20, 21, 0],
        &[20, 9, 0],
    ] {
        assert!(JsValueStore::from_bytes(bytes).is_none());
    }
}
