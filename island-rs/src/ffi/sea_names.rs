use std::{ptr, sync::OnceLock};

use crate::{rng::Rng, settlement_names::SettlementNames};

const CORPUS: &str = include_str!("sea_names.txt");

fn name_model() -> &'static SettlementNames {
    static MODEL: OnceLock<SettlementNames> = OnceLock::new();
    MODEL.get_or_init(|| {
        let stems: Vec<_> = CORPUS
            .lines()
            .filter_map(|name| {
                name.strip_prefix("Sea of ")
                    .or_else(|| name.strip_suffix(" Sea"))
                    .or_else(|| name.strip_suffix(" Ocean"))
            })
            .map(|stem| stem.strip_prefix("the ").unwrap_or(stem))
            .collect();
        SettlementNames::from_corpus(&stems.join("\n"))
    })
}

fn generate(seed: u64) -> String {
    let mut rng = Rng::new(seed);
    let form = rng.next_u64() % 3;
    let stem = name_model().name(rng.next_u64());
    match form {
        0 => format!("{stem} Sea"),
        1 => format!("Sea of {stem}"),
        _ => format!("{stem} Ocean"),
    }
}

/// Returns the number of bytes written, or zero if the buffer is too small.
///
/// # Safety
///
/// A non-null output must be writable for capacity bytes. The bytes written
/// are UTF-8 and do not include a trailing NUL.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn GenerateMotuSeaName(seed: u64, output: *mut u8, capacity: i32) -> i32 {
    let Ok(capacity) = usize::try_from(capacity) else {
        return 0;
    };
    if output.is_null() || capacity == 0 {
        return 0;
    }

    let name = generate(seed);
    let bytes = name.as_bytes();
    if bytes.len() > capacity {
        return 0;
    }
    // SAFETY: The caller supplies a writable buffer and the checked length fits.
    unsafe { ptr::copy_nonoverlapping(bytes.as_ptr(), output, bytes.len()) };
    i32::try_from(bytes.len()).expect("byte count fits the supplied capacity")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn makes_invented_names_in_each_form() {
        let mut forms = [false; 3];
        for seed in 0..256 {
            let name = generate(seed);
            assert_eq!(name, generate(seed));
            assert!(name.encode_utf16().count() <= 48);
            assert!(!CORPUS.lines().any(|real_name| real_name == name));
            let matches = [
                name.ends_with(" Sea"),
                name.starts_with("Sea of "),
                name.ends_with(" Ocean"),
            ];
            assert_eq!(matches.iter().filter(|&&found| found).count(), 1);
            for (form, found) in forms.iter_mut().zip(matches) {
                *form |= found;
            }
        }
        assert_eq!(forms, [true; 3]);
    }

    #[test]
    fn writes_utf8_to_the_caller_buffer() {
        let seed = 42;
        let mut output = [0xFF; 128];
        let mut short = [0xFF; 1];
        // SAFETY: Both arrays are writable for the given lengths.
        unsafe {
            assert_eq!(GenerateMotuSeaName(seed, short.as_mut_ptr(), 1), 0);
            assert_eq!(short, [0xFF]);
            assert_eq!(GenerateMotuSeaName(seed, ptr::null_mut(), 128), 0);
            let written = GenerateMotuSeaName(seed, output.as_mut_ptr(), 128) as usize;
            assert_eq!(
                std::str::from_utf8(&output[..written]),
                Ok(generate(seed).as_str())
            );
            assert_eq!(output[written], 0xFF);
        }
    }
}
