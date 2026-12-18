# Cargo signature regressions

The Cargo analyzer now compares declarations separately. The regression tests in `crates/monochange_cargo/src/__tests__/analysis_tests.rs` reduce each upstream diff to the relevant Rust surface.

| Historical change                                             | Before                                                                        | After                                                          |
| ------------------------------------------------------------- | ----------------------------------------------------------------------------- | -------------------------------------------------------------- |
| [mediapipe #8](https://github.com/leptoskit/mediapipe/pull/8) | Removed and replaced a grouped export                                         | Only `try_host_plugin` added                                   |
| [mediapipe #6](https://github.com/leptoskit/mediapipe/pull/6) | Both `guest` and `GuestMediaPipe` counted as breaking                         | One inconclusive private-field finding with a patch suggestion |
| [pina #661](https://github.com/pina-rs/pina/pull/661)         | A tail expression changed the trait signature despite a compatible assessment | No signature change                                            |
| [pina #668](https://github.com/pina-rs/pina/pull/668)         | Importing `std::io` changed `SkillError::Write`                               | No signature change                                            |
| [pina #579](https://github.com/pina-rs/pina/pull/579)         | Builder docs already ignored                                                  | Still ignored                                                  |

At `13e5fb2f`, running `cargo test --locked -p monochange_cargo --all-features signature_regression` with the new cases produced 13 failures and 31 passes. After the fix, `cargo test --locked -p monochange_cargo --all-features` passed all 210 tests, including removals, required methods, dyn compatibility, nested declarations, ABI, and import shadowing.

Syntax analysis cannot prove auto traits or resolve arbitrary imports. Check private storage changes for `Send` and `Sync` effects. The import pass only expands explicit, unambiguous `std` and `core` paths within one module.
