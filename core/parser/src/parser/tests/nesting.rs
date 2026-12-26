use crate::{Error, Parser, Source};
use boa_ast::scope::Scope;
use boa_interner::Interner;

/// Parses with a stack limit that leaves plenty of room on the thread of a test.
fn parse(source: &str) -> Result<(), Error> {
    let mut parser = Parser::new(Source::from_bytes(source));
    parser.set_stack_limit(512 * 1024);
    parser
        .parse_script(&Scope::new_global(), &mut Interner::default())
        .map(|_| ())
}

fn nest(open: &str, inner: &str, close: &str) -> String {
    const LEVELS: usize = 20_000;
    format!("{}{inner}{}", open.repeat(LEVELS), close.repeat(LEVELS))
}

#[test]
fn deep_nesting_is_a_syntax_error() {
    for source in [
        nest("(", "1", ")"),
        nest("[", "", "]"),
        format!("x = {}", nest("{ a: ", "1", " }")),
        format!("x = {}", nest("`${", "1", "}`")),
        nest("f(", "1", ")"),
        nest("(function () { return ", "1", " })"),
        nest("(class { a = ", "1", " })"),
        nest("{", "", "}"),
        nest("if (a) {} else ", "{}", ""),
        nest("for (;;) ", "{}", ""),
        nest("a ? 1 : ", "2", ""),
        nest("a || ", "b", ""),
        nest("a ** ", "b", ""),
        nest("a = ", "b", ""),
        nest("() => ", "1", ""),
        nest("!", "a", ""),
        nest("typeof ", "a", ""),
        nest("new ", "A", ""),
        format!("let {} = 1", nest("[", "a", "]")),
        format!("let {} = 1", nest("{ a: ", "b", " }")),
        format!("async function f() {{ {} }}", nest("await ", "1", "")),
        format!("function* f() {{ {} }}", nest("yield ", "1", "")),
    ] {
        let start: String = source.chars().take(40).collect();
        let error = parse(&source).expect_err("nested too deeply");
        assert!(
            error.to_string().contains("nested too deeply"),
            "unexpected error for `{start}`: {error}"
        );
    }
}

#[test]
fn parser_is_usable_up_to_the_limit() {
    parse(&format!("{}1{}", "(".repeat(5), ")".repeat(5))).unwrap();
    // Statements in sequence don't nest.
    parse(&"{ (1) }".repeat(5_000)).unwrap();
}
