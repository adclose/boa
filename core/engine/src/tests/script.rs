use crate::{Context, JsValue, Script, Source, js_string};

#[test]
fn code_can_run_in_other_realms() {
    let code = r"
        (function () {
            class A { #x = 1; get x() { return this.#x; } }
            globalThis.count = (globalThis.count ?? 0) + new A().x;
            globalThis.list = [];
            globalThis.isOwn = () => list instanceof Array && globalThis.count === count;
        })();
    ";
    let mut original = Context::default();
    let script = Script::parse(Source::from_bytes(code), None, &mut original).unwrap();

    script.codeblock(&mut original).unwrap();

    let mut context = Context::default();
    let realms = [
        context.realm().clone(),
        context.create_realm().unwrap(),
        context.create_realm().unwrap(),
    ];
    for realm in &realms {
        let script = script.with_realm(realm.clone(), &mut context).unwrap();
        script.evaluate(&mut context).unwrap();
    }
    for realm in realms {
        let outer = context.enter_realm(realm);
        let result = context.eval(Source::from_bytes("[count, isOwn()].join()"));
        assert_eq!(result.unwrap(), JsValue::from(js_string!("1,true")));
        context.enter_realm(outer);
    }
    let result = original.eval(Source::from_bytes("typeof count"));
    assert_eq!(result.unwrap(), JsValue::from(js_string!("undefined")));
}

#[test]
fn code_with_declarations_stays_in_its_realm() {
    let mut context = Context::default();
    let realm = context.create_realm().unwrap();
    for code in ["var a", "let b", "function c() {}"] {
        let script = Script::parse(Source::from_bytes(code), None, &mut context).unwrap();
        assert!(script.with_realm(realm.clone(), &mut context).is_err());
    }
}
