use rand::distributions::{Alphanumeric, DistString};

pub fn mangle_fn(fn_name: String) -> String {
    format!("{}{}", fn_name, Alphanumeric.sample_string(&mut rand::thread_rng(), 16))
}