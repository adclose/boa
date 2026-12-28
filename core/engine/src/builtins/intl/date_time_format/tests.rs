use indoc::indoc;

use crate::{TestAction, js_str, run_test_actions};

// Intl.DateTimeFormat tests

#[cfg(feature = "intl_bundled")]
#[test]
fn dtf_basic() {
    run_test_actions([
        TestAction::run(indoc! {"
            // Setup date
            const date = new Date(Date.UTC(2020, 11, 20, 3, 23, 16, 738));

            let formatter = new Intl.DateTimeFormat('en-US');
            let result = formatter.format(date);
        "}),
        TestAction::assert_eq("result === '12/20/2020'", true),
    ]);
    run_test_actions([
        TestAction::run(indoc! {"
            // Setup date
            const date = new Date(Date.UTC(2020, 11, 20, 3, 23, 16, 738));

            let formatter = new Intl.DateTimeFormat('en-US', { dateStyle: 'full' });
            let result = formatter.format(date);
        "}),
        TestAction::assert_eq("result === 'Sunday, December 20, 2020'", true),
    ]);
    run_test_actions([
        TestAction::run(indoc! {"
            // Setup date
            const date = new Date(Date.UTC(2020, 11, 20, 3, 23, 16, 738));

            let formatter = new Intl.DateTimeFormat('en-GB');
            let result = formatter.format(date);
        "}),
        TestAction::assert_eq("result === '20/12/2020'", true),
    ]);
    run_test_actions([
        TestAction::run(indoc! {"
            // Setup date
            const date = new Date(Date.UTC(2020, 11, 20, 3, 23, 16, 738));

            let formatter = new Intl.DateTimeFormat('en-GB', {
                dateStyle: 'full',
                timeStyle: 'long',
            });
            let result = formatter.format(date);
        "}),
        TestAction::assert_eq("result === 'Sunday, 20 December 2020 at 03:23:16'", true),
    ]);
    run_test_actions([
        TestAction::run(indoc! {"
            // Setup date
            const date = new Date(Date.UTC(2020, 11, 20, 3, 23, 16, 738));

            let formatter = new Intl.DateTimeFormat('en-GB', {
                dateStyle: 'full',
                timeStyle: 'long',
                timeZone: 'Australia/Sydney',
            });
            let result = formatter.format(date);
        "}),
        TestAction::assert_eq("result === 'Sunday, 20 December 2020 at 14:23:16'", true),
    ]);
}

#[cfg(feature = "intl_bundled")]
#[test]
fn date_to_locale_string() {
    run_test_actions([
        TestAction::run(indoc! {"
            // Setup date
            const date = new Date(Date.UTC(2021, 3, 12, 6, 7));

            let result = date.toLocaleString('en-US', { dateStyle: 'short' });
        "}),
        TestAction::assert_eq("result === '4/12/21'", true),
    ]);
    run_test_actions([
        TestAction::run(indoc! {"
            // Setup date
            const date = new Date(Date.UTC(2021, 3, 12, 6, 7));

            let result = date.toLocaleString('en-US', { timeStyle: 'short' });
        "}),
        TestAction::assert_eq("result === '6:07\u{202f}AM'", true),
    ]);
}

#[cfg(feature = "intl_bundled")]
#[test]
fn dtf_ctor_observable_behavior() {
    run_test_actions([
        TestAction::run(indoc! {"
            const expected = [];

            const proxyConstructor = new Proxy(Intl.DateTimeFormat, {
              get(target, prop) {
                if (prop === 'prototype') {
                  expected.push('prototype-access');
                }
                return target[prop];
              }
            });

            try {
              new proxyConstructor('en', { timeZone: 'Invalid/Zone' });
            } catch (e) {
              expected.push('error-thrown');
            }
        "}),
        TestAction::assert_eq("expected.length === 2", true),
        TestAction::assert_eq("expected[0] === 'prototype-access'", true),
        TestAction::assert_eq("expected[1] === 'error-thrown'", true),
    ]);
}

#[cfg(feature = "intl_bundled")]
#[test]
fn dtf_follows_the_options() {
    run_test_actions([
        TestAction::run(
            "const format = (options, locale = 'en-US') =>
                new Intl.DateTimeFormat(locale, { timeZone: 'UTC', ...options }).format(new Date(0)).replaceAll('\\u202f', ' ');",
        ),
        // Years have four digits unless two are asked for
        TestAction::assert_eq("format({})", js_str!("1/1/1970")),
        TestAction::assert_eq("format({ dateStyle: 'short' })", js_str!("1/1/70")),
        TestAction::assert_eq(
            "format({ year: 'numeric', month: '2-digit', day: '2-digit' })",
            js_str!("01/01/1970"),
        ),
        TestAction::assert_eq("format({}, 'fr')", js_str!("01/01/1970")),
        // Hour cycles
        TestAction::assert_eq(
            "format({ hour: 'numeric', minute: 'numeric' })",
            js_str!("12:00 AM"),
        ),
        TestAction::assert_eq(
            "format({ hour: 'numeric', minute: 'numeric', hour12: false })",
            js_str!("00:00"),
        ),
        // The names of time zones depend on the time
        TestAction::assert_eq(
            "format({ hour: 'numeric', timeZone: 'America/New_York', timeZoneName: 'short' })",
            js_str!("7 PM EST"),
        ),
        TestAction::assert_eq(
            "format({ hour: 'numeric', timeZone: 'Asia/Tokyo', timeZoneName: 'short' })",
            js_str!("9 AM GMT+9"),
        ),
    ]);
}

#[cfg(feature = "intl_bundled")]
#[test]
fn hosts_can_set_the_default_locale() {
    let mut context = crate::Context::default();
    assert!(context.set_default_locale("de"));
    assert!(!context.set_default_locale("not a locale"));
    let result = context
        .eval(crate::Source::from_bytes("(1234.5).toLocaleString()"))
        .unwrap();
    assert_eq!(result.as_string().unwrap(), "1.234,5");
}

#[cfg(feature = "intl_bundled")]
#[test]
fn words_can_be_segmented() {
    run_test_actions([TestAction::assert_eq(
        "[...new Intl.Segmenter('en', { granularity: 'word' }).segment('Hi there')].length",
        3,
    )]);
}
