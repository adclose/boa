use crate::extensions::{ConsoleExtension, WebAssemblyExtension};
use crate::test::{TestAction, run_test_actions_with};
use boa_engine::object::builtins::{AlignedVec, JsArrayBuffer};
use boa_engine::property::Attribute;
use boa_engine::{Context, JsString, js_string};
use indoc::indoc;

/// Runs `script` with the variable `bytes` for the module `wat`. The function `throws` gives the
/// name of the error of a function.
fn run(wat: &str, script: &'static str) {
    let wasm = wat::parse_str(wat).unwrap();
    let mut context = Context::default();
    crate::register(
        (ConsoleExtension::default(), WebAssemblyExtension),
        None,
        &mut context,
    )
    .unwrap();
    let buffer =
        JsArrayBuffer::from_byte_block(AlignedVec::from_slice(0, &wasm), &mut context).unwrap();
    let name: JsString = js_string!("bytes");
    context
        .register_global_property(name, buffer, Attribute::all())
        .unwrap();
    run_test_actions_with(
        [
            TestAction::harness(),
            TestAction::run(indoc! {r#"
                function throws(f) {
                    try { f(); } catch (e) { return e.name; }
                    return "nothing";
                }
                function make(imports) {
                    return new WebAssembly.Instance(new WebAssembly.Module(bytes), imports).exports;
                }
            "#}),
            TestAction::run(script),
        ],
        &mut context,
    );
}

#[test]
fn namespace() {
    run(
        "(module)",
        indoc! {r#"
            assertEq(Object.prototype.toString.call(WebAssembly), "[object WebAssembly]");
            assertEq(typeof WebAssembly.Module, "function");
            assertEq(Object.keys(globalThis).includes("WebAssembly"), false);
            assertEq(WebAssembly, WebAssembly);
            assertEq(WebAssembly.validate(bytes), true);
            assertEq(WebAssembly.validate(new Uint8Array([1, 2, 3])), false);
            assertEq(throws(() => new WebAssembly.Module(new Uint8Array(3))), "CompileError");
            assertEq(throws(() => new WebAssembly.Module(3)), "TypeError");
            const error = new WebAssembly.RuntimeError("x");
            assertEq(error instanceof Error, true);
            assertEq(String(error), "RuntimeError: x");
            WebAssembly = 1;
            assertEq(WebAssembly, 1);
        "#},
    );
}

#[test]
fn numbers() {
    run(
        r#"(module
            (func (export "add") (param i32 i32) (result i32)
                (i32.add (local.get 0) (local.get 1)))
            (func (export "add64") (param i64 i64) (result i64)
                (i64.add (local.get 0) (local.get 1)))
            (func (export "half") (param f32) (result f32)
                (f32.div (local.get 0) (f32.const 2)))
            (func (export "swap") (param f64 i32) (result i32 f64)
                (local.get 1) (local.get 0))
            (func (export "nothing"))
            (func (export "div") (param i32 i32) (result i32)
                (i32.div_s (local.get 0) (local.get 1)))
            (func $loop (export "loop") (call $loop) (call $loop))
        )"#,
        indoc! {r#"
            const e = make();
            assertEq(Object.getPrototypeOf(e), null);
            assertEq(Object.isFrozen(e), true);
            assertEq(Object.keys(e).join(), "add,add64,half,swap,nothing,div,loop");
            assertEq(e.add(1, 2), 3);
            assertEq(e.add(0x7fffffff, 1), -0x80000000);
            assertEq(e.add("4", { valueOf: () => 5 }), 9);
            assertEq(e.add(), 0);
            assertEq(e.add.length, 2);
            assertEq(e.add.name, "0");
            assertEq(e.add64(2n ** 63n - 1n, 1n), -(2n ** 63n));
            assertEq(throws(() => e.add64(1, 2)), "TypeError");
            assertEq(e.half(3), 1.5);
            assertEq(e.swap(1.5, 2).join(), "2,1.5");
            assertEq(e.nothing(), undefined);
            assertEq(throws(() => e.div(1, 0)), "RuntimeError");
            assertEq(throws(() => e.loop()), "RangeError");
            assertEq(e.add(1, 2), 3);
        "#},
    );
}

#[test]
fn imports() {
    run(
        r#"(module
            (import "env" "f" (func $f (param i32 f64) (result i32)))
            (import "env" "pair" (func $pair (result i32 i32)))
            (import "env" "g" (global $g i32))
            (func (export "call") (param i32) (result i32)
                (i32.add (call $f (local.get 0) (f64.const 0.5)) (global.get $g)))
            (func (export "sub") (result i32) (call $pair) (i32.sub))
            (func (export "twice") (result i32)
                (i32.add (call $f (i32.const 1) (f64.const 1)) (call $f (i32.const 2) (f64.const 2))))
            (func (export "tail") (param i32) (result i32)
                (return_call $f (local.get 0) (f64.const 0.25)))
            (func (export "viaTail") (param i32) (result i32)
                (i32.mul (i32.const 10) (call 5 (local.get 0))))
            (export "again" (func $f))
        )"#,
        indoc! {r#"
            const calls = [];
            const env = {
                f(...args) { calls.push(args.join()); return args[0] * 2; },
                pair() { return new Set([9, 4]); },
                g: 100,
            };
            const module = new WebAssembly.Module(bytes);
            assertEq(JSON.stringify(WebAssembly.Module.imports(module)[2]),
                '{"module":"env","name":"g","kind":"global"}');
            assertEq(JSON.stringify(WebAssembly.Module.exports(module)[0]),
                '{"name":"call","kind":"function"}');
            const e = make({ env });
            assertEq(e.call(3), 106);
            assertEq(e.sub(), 5);
            assertEq(e.twice(), 6);
            assertEq(e.tail(4), 8);
            assertEq(e.viaTail(4), 80);
            assertEq(e.again(7, 8), 14);
            assertEq(calls.join(" "), "3,0.5 1,1 2,2 4,0.25 4,0.25 7,8");

            env.f = () => { throw new SyntaxError("mine"); };
            assertEq(throws(() => make({ env }).call(1)), "SyntaxError");
            env.f = () => { let e2 = e.call(1); return e2; };
            assertEq(make({ env }).call(1), 202);
            env.pair = () => [1];
            assertEq(throws(() => make({ env }).sub()), "TypeError");

            assertEq(throws(() => make()), "TypeError");
            assertEq(throws(() => make({})), "TypeError");
            assertEq(throws(() => make({ env: {} })), "LinkError");
            assertEq(throws(() => make({ env: { ...env, g: "1" } })), "LinkError");
        "#},
    );
}

#[test]
fn recursion_through_javascript() {
    run(
        r#"(module
            (import "env" "f" (func $f (param i32) (result i32)))
            (func (export "g") (param i32) (result i32)
                (i32.add (i32.const 1) (call $f (local.get 0)))))"#,
        indoc! {r#"
            const e = make({ env: { f: (n) => (n === 0 ? 0 : e.g(n - 1)) } });
            assertEq(e.g(100), 101);
            assertEq(e.g(100), 101);
        "#},
    );
}

#[test]
fn memory() {
    run(
        r#"(module
            (import "env" "during" (func $during))
            (memory (export "memory") 1 4)
            (data (i32.const 8) "hello")
            (func (export "load") (param i32) (result i32) (i32.load8_u (local.get 0)))
            (func (export "store") (param i32 i32) (i32.store8 (local.get 0) (local.get 1)))
            (func (export "grow") (result i32) (memory.grow (i32.const 1)))
            (func (export "call") (result i32)
                (i32.store8 (i32.const 0) (i32.const 1))
                (call $during)
                (i32.store8 (i32.const 1) (i32.const 77))
                (i32.load8_u (i32.const 0))))"#,
        indoc! {r#"
            let during = () => {};
            const e = make({ env: { during: () => during() } });
            const { memory } = e;
            assertEq(memory instanceof WebAssembly.Memory, true);
            const { buffer } = memory;
            assertEq(memory.buffer, buffer);
            assertEq(buffer.byteLength, 65536);
            const view = new Uint8Array(buffer);
            assertEq(String.fromCharCode(...view.subarray(8, 13)), "hello");
            view[100] = 42;
            assertEq(e.load(100), 42);
            e.store(101, 43);
            assertEq(view[101], 43);

            // Both sides see what the other one has written while a call is paused.
            during = () => { assertEq(view[0], 1); view[0] = 5; };
            assertEq(e.call(), 5);
            assertEq(view[1], 77);

            // It can't be taken away.
            if (buffer.transfer) assertEq(throws(() => buffer.transfer()), "TypeError");
            assertEq(view[100], 42);

            // Growing detaches the buffer.
            assertEq(memory.grow(1), 1);
            assertEq(buffer.byteLength, 0);
            assertEq(view.length, 0);
            assertEq(view[100], undefined);
            assertEq(memory.buffer.byteLength, 131072);
            assertEq(new Uint8Array(memory.buffer)[100], 42);
            const second = memory.buffer;
            assertEq(e.grow(), 2);
            assertEq(second.byteLength, 0);
            assertEq(memory.buffer.byteLength, 196608);
            const third = memory.buffer;
            assertEq(memory.grow(0), 3);
            assertEq(third.byteLength, 0);

            // Also while a call is paused
            during = () => { memory.grow(1); new Uint8Array(memory.buffer)[0] = 9; };
            assertEq(e.call(), 9);
            assertEq(new Uint8Array(memory.buffer)[1], 77);
            assertEq(throws(() => memory.grow(1)), "RangeError");
            assertEq(throws(() => e.load(4 * 65536)), "RuntimeError");
        "#},
    );
}

#[test]
fn memory_object() {
    run(
        r#"(module
            (import "env" "memory" (memory 1))
            (data (i32.const 4) "\07")
            (func (export "load") (param i32) (result i32) (i32.load (local.get 0))))"#,
        indoc! {r#"
            const memory = new WebAssembly.Memory({ initial: 1, maximum: 2 });
            const view = new Uint8Array(memory.buffer);
            const e = make({ env: { memory } });
            assertEq(view[4], 7);
            new DataView(memory.buffer).setUint32(16, 123456, true);
            assertEq(e.load(16), 123456);
            memory.grow(1);
            assertEq(e.load(65536), 0);
            assertEq(throws(() => memory.grow(1)), "RangeError");

            const empty = new WebAssembly.Memory({ initial: 0 });
            const { buffer } = empty;
            assertEq(buffer.byteLength, 0);
            empty.grow(1);
            assertEq(empty.buffer.byteLength, 65536);
            assertEq(empty.buffer === buffer, false);

            assertEq(throws(() => new WebAssembly.Memory()), "TypeError");
            assertEq(throws(() => new WebAssembly.Memory({ initial: -1 })), "TypeError");
            assertEq(throws(() => new WebAssembly.Memory({ initial: 2, maximum: 1 })), "RangeError");
            assertEq(throws(() => make({ env: { memory: empty.buffer } })), "LinkError");
            assertEq(throws(() => make({ env: { memory: new WebAssembly.Memory({ initial: 0 }) } })), "LinkError");
            assertEq(throws(() => WebAssembly.Memory.prototype.buffer), "TypeError");
        "#},
    );
}

/// A buffer may outlive everything else of the module.
#[test]
fn buffer_keeps_memory() {
    run(
        r#"(module (memory (export "memory") 1))"#,
        indoc! {r#"
            const view = new Uint8Array(make().memory.buffer);
            view.fill(3);
            for (let i = 0; i < 20000; i++) [{}, {}];
            for (let i = 0; i < 10; i++) make().memory.buffer;
            assertEq(view[65535], 3);
        "#},
    );
}

#[test]
fn tables_and_references() {
    run(
        r#"(module
            (table (export "table") 3 funcref)
            (table $extern (export "extern") 1 externref)
            (elem (i32.const 0) $one $two)
            (func $one (export "one") (result i32) (i32.const 1))
            (func $two (result i32) (i32.const 2))
            (func (export "call") (param i32) (result i32)
                (call_indirect (result i32) (local.get 0)))
            (func (export "same") (param externref) (result externref)
                (table.set $extern (i32.const 0) (local.get 0))
                (table.get $extern (i32.const 0)))
            (func (export "get") (param i32) (result funcref) (table.get 0 (local.get 0))))"#,
        indoc! {r#"
            const e = make();
            const { table } = e;
            assertEq(table.length, 3);
            assertEq(table.get(0), e.one);
            assertEq(e.get(0), e.one);
            assertEq(table.get(1), table.get(1));
            assertEq(table.get(1)(), 2);
            assertEq(table.get(2), null);
            assertEq(e.call(1), 2);
            table.set(1, e.one);
            assertEq(e.call(1), 1);
            table.set(1);
            assertEq(throws(() => e.call(1)), "RuntimeError");
            assertEq(table.grow(2, e.one), 3);
            assertEq(e.call(4), 1);
            assertEq(throws(() => table.get(5)), "RangeError");
            assertEq(throws(() => table.set(0, () => 1)), "TypeError");

            const object = {};
            for (const value of [object, "text", 1.5, undefined, null, Symbol.iterator, true]) {
                assertEq(e.same(value), value);
                assertEq(e.extern.get(0), value);
            }
            assertEq(1 / e.same(0), Infinity);
            assertEq(1 / e.same(-0), -Infinity);
            const externs = new WebAssembly.Table({ element: "externref", initial: 2 }, object);
            assertEq(externs.get(1), object);
            assertEq(throws(() => new WebAssembly.Table({ element: "i32", initial: 2 })), "TypeError");
        "#},
    );
}

#[test]
fn globals() {
    run(
        r#"(module
            (import "env" "g" (global $g (mut i32)))
            (global (export "constant") i64 (i64.const 5))
            (func (export "inc") (global.set $g (i32.add (global.get $g) (i32.const 1)))))"#,
        indoc! {r#"
            const g = new WebAssembly.Global({ value: "i32", mutable: true }, 41);
            const e = make({ env: { g } });
            e.inc();
            assertEq(g.value, 42);
            g.value = 7;
            e.inc();
            assertEq(g + 0, 8);
            assertEq(e.constant.value, 5n);
            assertEq(throws(() => { "use strict"; e.constant.value = 1n; }), "TypeError");
            assertEq(new WebAssembly.Global({ value: "f64" }).value, 0);
            assertEq(throws(() => new WebAssembly.Global({ value: "i64" }, 1)), "TypeError");
            assertEq(throws(() => make({ env: { g: 1 } })), "LinkError");
        "#},
    );
}

#[test]
fn start_function() {
    run(
        r#"(module
            (import "env" "log" (func $log (param i32)))
            (memory (export "memory") 1)
            (func $start (i32.store8 (i32.const 0) (i32.const 6)) (call $log (i32.const 3)))
            (func (export "f"))
            (start $start)
            (data (i32.const 1) "x"))"#,
        indoc! {r#"
            const log = [];
            const module = new WebAssembly.Module(bytes);
            assertEq(WebAssembly.Module.exports(module).length, 2);
            const e = new WebAssembly.Instance(module, { env: { log: (n) => log.push(n) } }).exports;
            assertEq(log.join(), "3");
            assertEq(Object.keys(e).join(), "memory,f");
            assertEq(new Uint8Array(e.memory.buffer)[0], 6);
            assertEq(throws(() => make({ env: { log() { throw new EvalError(); } } })), "EvalError");
        "#},
    );
    // Without exports
    run(
        r#"(module (import "env" "log" (func $log)) (func $start (call $log)) (start $start))"#,
        indoc! {r#"
            let count = 0;
            const e = make({ env: { log: () => count++ } });
            assertEq(count, 1);
            assertEq(Object.keys(e).length, 0);
        "#},
    );
}

#[test]
fn promises() {
    let wasm = wat::parse_str(r#"(module (func (export "f") (result i32) (i32.const 4)))"#);
    let wasm = wasm.unwrap();
    let mut context = Context::default();
    crate::register(WebAssemblyExtension, None, &mut context).unwrap();
    let buffer =
        JsArrayBuffer::from_byte_block(AlignedVec::from_slice(0, &wasm), &mut context).unwrap();
    context
        .register_global_property(js_string!("bytes"), buffer, Attribute::all())
        .unwrap();
    let script = r#"
        (async () => {
            const out = [];
            const { module, instance } = await WebAssembly.instantiate(new Uint8Array(bytes));
            out.push(module instanceof WebAssembly.Module, instance.exports.f());
            out.push((await WebAssembly.instantiate(module)).exports.f());
            const response = { ok: true, arrayBuffer: async () => bytes };
            const streamed = await WebAssembly.instantiateStreaming(Promise.resolve(response), {});
            out.push(streamed.instance.exports.f());
            out.push(await WebAssembly.compileStreaming(response) instanceof WebAssembly.Module);
            out.push(await WebAssembly.compile(new Uint8Array(4)).catch((e) => e.name));
            out.push(await WebAssembly.compile().catch((e) => e.name));
            return out.join();
        })()
    "#;
    let promise = context
        .eval(boa_engine::Source::from_bytes(script))
        .unwrap()
        .as_promise()
        .unwrap();
    let result = promise.await_blocking(&mut context).unwrap();
    let expected = js_string!("true,4,4,4,true,CompileError,TypeError");
    assert_eq!(result.as_string(), Some(expected));
}

#[test]
fn custom_sections() {
    run(
        r#"(module (@custom "notes" "ab") (@custom "notes" "c") (@custom "other" "d"))"#,
        indoc! {r#"
            const module = new WebAssembly.Module(bytes);
            const sections = WebAssembly.Module.customSections(module, "notes");
            assertEq(sections.length, 2);
            assertEq(new Uint8Array(sections[0]).join(), "97,98");
        "#},
    );
}
