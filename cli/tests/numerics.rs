mod common;
use common::*;

#[test]
#[cfg(target_os = "linux")]
fn binary64_arithmetic_comparison_and_math() {
    assert_stdout(
        r#"
fn verifyEqual<T: Equatable>(a: T, b: T) {
    print(a == b);
}
let x = 2.5;
print(x + 1.25 == 3.75 && x - 1.25 == 1.25);
print(x * 2.0 == 5.0 && x / 2.0 == 1.25);
print(-x == -2.5 && +x == x && 1.25e2 == 125.0 && 5e-1 == 0.5);
print(x >= 2.5 && x > 1.0 && x <= 2.5 && x < 3.0);
verifyEqual(1.0, 1.0);
let zero = 0.0;
let negativeZero = -zero;
print(negativeZero == zero && (1.0 / negativeZero) < 0.0);
print(1.0 / zero == Float.infinity() && Float.infinity().isInfinite());
let nan = Float.nan();
print(nan.isNaN() && nan != nan && !(nan == nan));
print(!(nan < x) && !(nan > x) && !(nan <= x) && !(nan >= x));
print(x.isFinite() && !nan.isFinite() && !Float.infinity().isFinite());
print(x.round() == 2.0 && (3.5).round() == 4.0 && (-2.5).round() == -2.0);
print((-2.25).floor() == -3.0 && (-2.25).ceil() == -2.0 && (-2.25).trunc() == -2.0);
print((-5.0).abs() == 5.0 && (9.0).sqrt() == 3.0 && (-1.0).sqrt().isNaN());
"#,
        &"true\n".repeat(13),
    );
}

#[test]
#[cfg(target_os = "linux")]
fn integer_and_checked_conversion_boundaries() {
    assert_stdout(
        r#"
fn checked(value: Int?) {
    print(match value { some(n) => n.describe(), none => "none" });
}
fn isExact(value: Float?) -> Bool {
    ret match value { some(n) => true, none => false };
}
print(Int.maxValue() + 1 == Int.minValue() && Int.minValue() - 1 == Int.maxValue());
print(Int.maxValue() * 2 == -2 && -Int.minValue() == Int.minValue());
print(-7 / 3 == -2 && -7 % 3 == -1 && 7 % -3 == 1 && Int.minValue() % -1 == 0);
print((6).bitAnd(3) == 2 && (6).bitOr(3) == 7 && (6).bitXor(3) == 5 && (0).bitNot() == -1);
print((1).shiftLeft(63) == Int.minValue() && (-4).shiftRight(1) == -2 && (3).shiftLeft(0) == 3);
print(true.xor(false) && !true.xor(true) && !false.xor(false));
checked(Int.minValue().checkedAbs());
checked((-74).checkedAbs());
checked((-3.9).toInt());
checked((9223372036854774784.0).toInt());
checked((-9223372036854775808.0).toInt());
checked((-9223372036854777856.0).toInt());
checked((9223372036854775808.0).toInt());
checked(Float.nan().toInt());
checked(Float.infinity().toInt());
print((9007199254740993).toFloat() == 9007199254740992.0);
print(isExact(Int.minValue().toFloatExact()) && !isExact(Int.maxValue().toFloatExact()));
print(isExact((9007199254740992).toFloatExact()) && !isExact((9007199254740993).toFloatExact()));
"#,
        concat!(
            "true\ntrue\ntrue\ntrue\ntrue\ntrue\n",
            "none\n74\n-3\n9223372036854774784\n-9223372036854775808\n",
            "none\nnone\nnone\nnone\n",
            "true\ntrue\ntrue\n",
        ),
    );
}

#[test]
#[cfg(target_os = "linux")]
fn invalid_integer_division_and_shift_trap_at_runtime() {
    use std::{fs, process::Command};
    for expression in [
        "10 / 0",
        "10 % 0",
        "Int.minValue() / -1",
        "(1).shiftLeft(64)",
        "(1).shiftRight(-1)",
    ] {
        let directory = tempfile::tempdir().unwrap();
        fs::write(
            directory.path().join("main.rl"),
            format!("print({expression});"),
        )
        .unwrap();
        let build = Command::new(env!("CARGO_BIN_EXE_cli"))
            .current_dir(directory.path())
            .args(["main.rl", "-o", "run"])
            .output()
            .unwrap();
        assert!(
            build.status.success(),
            "{expression}: {}",
            String::from_utf8_lossy(&build.stderr)
        );
        let run = Command::new(directory.path().join("run"))
            .current_dir(directory.path())
            .output()
            .unwrap();
        assert!(!run.status.success(), "{expression} should trap");
        assert!(run.stdout.is_empty(), "{expression} unexpectedly printed");
    }
}

#[test]
fn machine_float_storage_and_implicit_mixed_arithmetic_stay_hidden() {
    assert_error("let x = (1.0).value;", "Primitive storage is private");
    assert_error(
        "let x = new Float { value: 1.0 };",
        "Use a literal to initialize Float",
    );
    assert_error("let x: Builtin.Float64 = 1.0;", "Builtin is private");
    assert_error("let x = 1.0 + 2;", "Type mismatch");
    assert_error("let x = 1e999;", "Invalid token");
}
