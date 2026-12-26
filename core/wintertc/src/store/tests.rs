use super::JsValueStore;
use boa_engine::error::{EngineError, RuntimeLimitError};
use boa_engine::{Context, Source};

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
