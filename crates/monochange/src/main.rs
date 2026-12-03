#![allow(unstable_features)]
#![allow(clippy::large_futures)]
#![feature(coverage_attribute)]

use std::process::ExitCode;

#[coverage(off)]
fn main() -> ExitCode {
	monochange::run_cli_binary_from_env_sync("monochange")
}
