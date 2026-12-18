#[path = "../../../configurator/ctrl-helper/build.rs"]
mod helper;

fn main() {
    if std::env::var_os("CARGO_FEATURE_LOADER_TEST").is_some() {
        helper::build("../../../configurator/ctrl-helper");
    }
}
