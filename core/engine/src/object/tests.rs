use crate::{JsNativeErrorKind, TestAction, run_test_actions};
use indoc::indoc;

#[test]
fn ordinary_has_instance_nonobject_prototype() {
    run_test_actions([TestAction::assert_native_error(
        indoc! {r#"
            function C() {}
            C.prototype = 1
            String instanceof C
        "#},
        JsNativeErrorKind::Type,
        "function has non-object prototype in instanceof check",
    )]);
}

#[test]
fn object_properties_return_order() {
    run_test_actions([
        TestAction::run_harness(),
        TestAction::run(indoc! {r#"
                var o = {
                    p1: 'v1',
                    p2: 'v2',
                    p3: 'v3',
                };
                o.p4 = 'v4';
                o[2] = 'iv2';
                o[0] = 'iv0';
                o[1] = 'iv1';
                delete o.p1;
                delete o.p3;
                o.p1 = 'v1';
            "#}),
        TestAction::assert(r#"arrayEquals(Object.keys(o), [ "0", "1", "2", "p2", "p4", "p1" ])"#),
        TestAction::assert(
            r#"arrayEquals(Object.values(o), [ "iv0", "iv1", "iv2", "v2", "v4", "v1" ])"#,
        ),
    ]);
}

#[test]
fn long_prototype_chain_does_not_overflow_the_stack() {
    run_test_actions([
        TestAction::run(
            "const base = { x: 1, get y() { return this.z; }, set w(v) { this.z = v; } };
             let o = base;
             for (let i = 0; i < 100000; i++) o = Object.create(o);",
        ),
        TestAction::assert("o.x === 1 && o.missing === undefined"),
        TestAction::assert("'x' in o && !('missing' in o)"),
        TestAction::assert("base.isPrototypeOf(o)"),
        TestAction::assert("o.w = 5; o.y === 5 && o.z === 5 && !('z' in base)"),
        TestAction::assert("o.x = 2; o.x === 2 && base.x === 1"),
        TestAction::assert("{ let n = 0; for (const k in o) n++; n === 4 }"),
        TestAction::assert("with (o) { x === 2 && typeof missing === 'undefined' }"),
    ]);
}
