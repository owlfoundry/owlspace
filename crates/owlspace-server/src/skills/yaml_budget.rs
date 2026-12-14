//! Count expanded YAML before materializing the MCP frontmatter JSON.

use serde::{
    Deserializer,
    de::{DeserializeSeed, Error, MapAccess, SeqAccess, Visitor},
};

pub(super) fn check(yaml: &str) -> Result<(), yaml_serde::Error> {
    let mut budget = Budget(256 * 1024);
    budget.deserialize(yaml_serde::Deserializer::from_str(yaml))
}

struct Budget(usize);

impl Budget {
    fn charge<E: Error>(&mut self, bytes: usize) -> Result<(), E> {
        self.0 = self
            .0
            .checked_sub(bytes)
            .ok_or_else(|| E::custom("expanded Skill frontmatter exceeds its size budget"))?;
        Ok(())
    }
}

impl<'de> DeserializeSeed<'de> for &mut Budget {
    type Value = ();

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        // Include the per-value punctuation and bound the number of structured values.
        self.charge(4)?;
        deserializer.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for &mut Budget {
    type Value = ();

    fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("bounded JSON-compatible YAML frontmatter")
    }

    fn visit_unit<E: Error>(self) -> Result<(), E> {
        Ok(())
    }

    fn visit_bool<E: Error>(self, _: bool) -> Result<(), E> {
        self.charge(5)
    }

    fn visit_i64<E: Error>(self, _: i64) -> Result<(), E> {
        self.charge(24)
    }

    fn visit_u64<E: Error>(self, _: u64) -> Result<(), E> {
        self.charge(24)
    }

    fn visit_f64<E: Error>(self, _: f64) -> Result<(), E> {
        self.charge(24)
    }

    fn visit_str<E: Error>(self, value: &str) -> Result<(), E> {
        self.charge(value.len())
    }

    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<(), M::Error> {
        while map.next_key_seed(&mut *self)?.is_some() {
            map.next_value_seed(&mut *self)?;
        }
        Ok(())
    }

    fn visit_seq<S: SeqAccess<'de>>(self, mut seq: S) -> Result<(), S::Error> {
        while seq.next_element_seed(&mut *self)?.is_some() {}
        Ok(())
    }
}
