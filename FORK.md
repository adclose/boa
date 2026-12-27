# About this fork

A fork of [boa-dev/boa](https://github.com/boa-dev/boa) that collects fixes for crashes, memory use
and speed ahead of upstream. It isn't affiliated with the upstream project; for anything else, use
upstream. The license is unchanged.

## Changes made here

Each is on its own branch, ready to propose upstream:

- `fix/native-recursion`: apply the recursion limit to `JSON.stringify`, `JSON.parse` with a reviver,
  `Array.prototype.flat` and `structuredClone`, instead of overflowing the native stack.
- `perf/operator-loop`: parse binary operators in one loop, which takes about half the stack.
- `fix/parser-stack-limit`: report a syntax error for source code that is nested too deeply, or has
  chains such as `a.b.c` that are too long, instead of overflowing the native stack.
- `fix/prototype-chain-recursion`: look up properties through long prototype chains in a loop, and
  apply the recursion limit to nested proxies, instead of overflowing the native stack.
- `fix/binding-pattern-commas` ([#5838](https://github.com/boa-dev/boa/issues/5838)): require commas
  between the elements of binding patterns.
- `fix/link-error-in-module-cycle` ([#5830](https://github.com/boa-dev/boa/issues/5830)): don't panic
  when linking fails within a module cycle.
- `fix/labelled-break-iterators` and `fix/destructuring-exhausted-iterator`
  ([#5671](https://github.com/boa-dev/boa/issues/5671)): close the iterators that a labelled `break`
  leaves, and don't advance an exhausted iterator when destructuring.
- `perf/regexp`: regular expressions that nobody modified skip the steps that can't be observed, and
  8-bit strings are matched without being copied ([#5587](https://github.com/boa-dev/boa/issues/5587)).
  This uses unreleased changes of [regress](https://github.com/ridiculousfish/regress), in
  `utils/regress`: its main branch as of December 2026 and the pull requests below.
- `fix/inline-cache-accessor`: don't panic, or call the wrong object, on the second access of a
  property whose getter or setter has replaced it.
- `feat/module-requests`: `Module::requests()` tells a host which modules one imports, so that it can
  load all of them at the same time. `ModuleLoader::start_dynamic_import()` lets it delay an `import()`.
- `feat/webassembly` ([#4379](https://github.com/boa-dev/boa/issues/4379)): the `WebAssembly`
  namespace, as `WebAssemblyExtension` of `boa_runtime` with the feature `wasm`. It runs modules
  with the interpreter [wasmi](https://github.com/wasmi-labs/wasmi). Not supported: shared memories,
  resizable buffers of memories, exception tags, and garbage-collected types.

Upstream pull requests #5638, #5660, #5661, #5675 and #5684 address the crashes of the first and third in other ways.

## Pull requests merged from upstream contributors

These changes are the work of the people listed here, who proposed them to the upstream project.
Their commits are merged with the original authorship. Thank you!

| Pull request | Change | Author |
| --- | --- | --- |
| [#5777](https://github.com/boa-dev/boa/pull/5777) | fix(string): avoid dangling pointer on empty slice | RAGHAV AGARWAL, jedel1043 |
| [#5639](https://github.com/boa-dev/boa/pull/5639) | fix(value): prevent saturation in ToInt8/ToUint8/ToInt16/ToUint16 for \|x\| >= 2^63 (#5632) | Paraspandey-debugs |
| [#5640](https://github.com/boa-dev/boa/pull/5640) | fix(bytecompiler): continue to an outer label of a multi-labelled loop | thelastbackspace |
| [#5822](https://github.com/boa-dev/boa/pull/5822) | fix(engine): don't panic when a sort comparator is inconsistent | Adrian Acurero |
| [#5769](https://github.com/boa-dev/boa/pull/5769) | fix(engine): do not size JsError::try_native by the length of AggregateError.errors | Vineet Tripathi |
| [#5778](https://github.com/boa-dev/boa/pull/5778) | Fix memory leak from untraced module namespace bindings (#5704) | Skand |
| [#5696](https://github.com/boa-dev/boa/pull/5696) | fix(object): key prototype transitions by address to break the strong-key cycle | Skand |
| [#5833](https://github.com/boa-dev/boa/pull/5833) | fix(wintertc): remove unsound mutation through shared Arc in JsValueStore | Pastoray |
| [#5612](https://github.com/boa-dev/boa/pull/5612) | Fix ArrayBuffer transfer after failed structured clone | Mansi Verma |
| [#5670](https://github.com/boa-dev/boa/pull/5670) | fix(wintertc): enforce max_buffer_size and fallible allocation during ArrayBuffer deserialization | abbujaa |
| [#5731](https://github.com/boa-dev/boa/pull/5731) | Apply the buffer size limit when ArrayBuffer transfer grows the buffer to close #5658 | Abdul Taufeeq |
| [#5615](https://github.com/boa-dev/boa/pull/5615) | feat: fix String.prototype.repeat in Vec of n JsStr views | basharkhan7776 |
| [#5650](https://github.com/boa-dev/boa/pull/5650) | feat(engine): stop running code through an interrupt flag | Bastien Faivre |
| [#5663](https://github.com/boa-dev/boa/pull/5663) | Forward `nth` and `size_hint` on `JsStr` windows iterator | Shu Chen |
| [#5665](https://github.com/boa-dev/boa/pull/5665) | fix(engine): bound the depth of the expanded object display | adisingh396 |
| [#5683](https://github.com/boa-dev/boa/pull/5683) | perf(parser): check ASCII identifier characters without the ICU lookup | g4lb |
| [#5677](https://github.com/boa-dev/boa/pull/5677) | Box large function expression variants | Uzair Aftab |
| [#5673](https://github.com/boa-dev/boa/pull/5673) | perf(json): parse JSON.parse input with a dedicated one-pass parser | Mlanawo MBECHEZI |
| [#5581](https://github.com/boa-dev/boa/pull/5581) | fix(bytecompiler): preserve numeric values in local postfix updates | Niloyyy |
| [#5641](https://github.com/boa-dev/boa/pull/5641) | fix(engine): correct computed class key evaluation timing | Shreyash Neeraj |
| [#5645](https://github.com/boa-dev/boa/pull/5645) | fix(number): emit round-trip digits in Number.prototype.toString(radix) | rishabhknowss |
| [#5695](https://github.com/boa-dev/boa/pull/5695) | fix(engine): take catch exception before running finally in try/catch/finally | Tarush Mohindru |
| [#5690](https://github.com/boa-dev/boa/pull/5690) | fix(engine): let class field initializers set the class's static private fields | Jürg Lehni |
| [#5691](https://github.com/boa-dev/boa/pull/5691) | fix(ast): give nested arrow functions the this of their enclosing function | Jürg Lehni |
| [#5702](https://github.com/boa-dev/boa/pull/5702) | fix: ensure JsValue equality and hashing consistency | RAGHAV AGARWAL |
| [#5719](https://github.com/boa-dev/boa/pull/5719) | fix: use CreateDataPropertyOrThrow for iterator spread into arrays | Beehtrix |
| [#5720](https://github.com/boa-dev/boa/pull/5720) | fix: invalidate unique shape when property attributes change in place | Beehtrix |
| [#5721](https://github.com/boa-dev/boa/pull/5721) | fix: respect proxy getPrototypeOf in for-in iteration | RAGHAV AGARWAL |
| [#5727](https://github.com/boa-dev/boa/pull/5727) | fix: handle zero BigInt with large shift amounts | RAGHAV AGARWAL |
| [#5745](https://github.com/boa-dev/boa/pull/5745) | Keep the pending return value while looking up an iterator's return method | Abdul Taufeeq |
| [#5748](https://github.com/boa-dev/boa/pull/5748) | Round exact ties up in Number.prototype.toExponential as the spec requires | Abdul Taufeeq |
| [#5767](https://github.com/boa-dev/boa/pull/5767) | Made RegExp replace and split step by code point under the v flag | Rehaan Ajani |
| [#5804](https://github.com/boa-dev/boa/pull/5804) | fix(typed_array): skip undefined elements in toLocaleString after the buffer is detached | basil-k-aji-dev |
| [#5543](https://github.com/boa-dev/boa/pull/5543) | fix(parser): reject a comma after an object rest element in assignment patterns | Javier Garcia |
| [#5785](https://github.com/boa-dev/boa/pull/5785) | Update the parser position after lexing a regex or template part | FrustratedBoy420 |
| [#5824](https://github.com/boa-dev/boa/pull/5824) | fix(parser): reject duplicate lexical names in function bodies | Vineet Tripathi |
| [#5733](https://github.com/boa-dev/boa/pull/5733) | Use the epoch offset for local time outside the platform's supported date range | Abdul Taufeeq |
| [#5744](https://github.com/boa-dev/boa/pull/5744) | Analyze the scopes of computed class method keys | Abdul Taufeeq |
| [#5743](https://github.com/boa-dev/boa/pull/5743) | Use the class prototype as the home object of instance fields and private accessors | Abdul Taufeeq |
| [#5631](https://github.com/boa-dev/boa/pull/5631) | fix the JS controlled lengths | basharkhan7776 |

### In regress

By ridiculousfish and the contributors of regress, on whose main branch the copy is based, and:

| Pull request | Change | Author |
| --- | --- | --- |
| [#224](https://github.com/ridiculousfish/regress/pull/224) | Skip an alternative whose first byte cannot match | Fela |
| [#226](https://github.com/ridiculousfish/regress/pull/226) | Add Latin-1 input: find_from_latin1 and match_at_latin1 | jasonwilliams |
| [#229](https://github.com/ridiculousfish/regress/pull/229) | Reuse the backtracking stack across lookarounds and allocate it lazily | Cong-Cong Pan |
| [#230](https://github.com/ridiculousfish/regress/pull/230) | Add Regex::is_match without building a Match | Cong-Cong Pan |
| [#232](https://github.com/ridiculousfish/regress/pull/232) | Map capture group names by group index in lookbehinds | İzzet Emre Demir |
| [#235](https://github.com/ridiculousfish/regress/pull/235) | Track nested alternatives with a stack, and pack the Unicode tables | ridiculousfish |

## Reviewed but not merged

- #5518 broke two test262 tests that pass on main.
- #5604 copies the whole scope chain on every function call.
