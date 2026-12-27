use aicode::{Program, native};

fn specialized(src: &str) -> bool {
    native::generate(&Program::compile(src).unwrap())
        .unwrap()
        .contains("fn fast_entry(")
}
#[test]
fn specializes_checked_numeric_programs_independent_of_names() {
    for code in [
        include_str!("../examples/positive.ai"),
        include_str!("../examples/squares.ai"),
        include_str!("../examples/dot.ai"),
        "ints nums return prod nums",
        "ints nums set s 0 each n nums set s add s mul 2 n end return s",
        "int limit set total 0 range j limit set total add total j end return total",
        "int a int b return gt add a 2 b",
    ] {
        assert!(specialized(code), "{code}");
    }
}
#[test]
fn never_skip_validation_or_replay_effects() {
    for code in [
        "ints ignored return 4",
        "ints xs return len xs",
        "str name return eq name \"yes\"",
        "return len read \"sample.txt\"",
        include_str!("../examples/factorials.ai"),
        include_str!("../examples/rolling.ai"),
    ] {
        assert!(!specialized(code), "{code}");
    }
}
