//! Preserve 64-bit seeds through JavaScript JSON without silently rounding them.
use serde::{Deserialize, Deserializer, Serializer, de::Error};

pub fn serialize<S: Serializer>(seed: &u64, out: S) -> Result<S::Ok, S::Error> {
    if *seed > (1 << 53) - 1 {
        out.collect_str(seed)
    } else {
        out.serialize_u64(*seed)
    }
}

pub fn deserialize<'de, D: Deserializer<'de>>(input: D) -> Result<u64, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Seed {
        Number(u64),
        Text(String),
    }
    match Seed::deserialize(input)? {
        Seed::Number(seed) => Ok(seed),
        Seed::Text(s) => s.parse().map_err(D::Error::custom),
    }
}
