//! Typed key-value bag modeled after `android.os.Bundle`.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use zydra_abi::DexValue;

/// Typed values storable inside a [`Bundle`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum BundleValue {
    String(String),
    Int(i32),
    Long(i64),
    Float(f32),
    Bool(bool),
    Bytes(Vec<u8>),
}

impl BundleValue {
    /// Convert a primitive or string value into a [`DexValue`] when representable.
    pub fn to_dex_value(&self) -> Option<DexValue> {
        match self {
            Self::String(s) => Some(DexValue::String(s.clone())),
            Self::Int(v) => Some(DexValue::Int(*v)),
            Self::Long(v) => Some(DexValue::Long(*v)),
            Self::Float(v) => Some(DexValue::Float(*v)),
            Self::Bool(v) => Some(DexValue::Bool(*v)),
            Self::Bytes(_) => None,
        }
    }

    /// Construct a [`BundleValue`] from a compatible [`DexValue`].
    pub fn from_dex_value(value: &DexValue) -> Option<Self> {
        match value {
            DexValue::String(s) => Some(Self::String(s.clone())),
            DexValue::Int(v) => Some(Self::Int(*v)),
            DexValue::Byte(v) => Some(Self::Int(i32::from(*v))),
            DexValue::Short(v) => Some(Self::Int(i32::from(*v))),
            DexValue::Char(v) => Some(Self::Int(i32::from(*v))),
            DexValue::Long(v) => Some(Self::Long(*v)),
            DexValue::Float(v) => Some(Self::Float(*v)),
            DexValue::Bool(v) => Some(Self::Bool(*v)),
            _ => None,
        }
    }
}

/// Clean-room Android `android.os.Bundle` supporting typed key-value extras and state saving.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Bundle {
    entries: BTreeMap<String, BundleValue>,
}

impl Bundle {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn contains_key(&self, key: &str) -> bool {
        self.entries.contains_key(key)
    }

    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.entries.keys().map(String::as_str)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &BundleValue)> {
        self.entries.iter().map(|(k, v)| (k.as_str(), v))
    }

    pub fn remove(&mut self, key: &str) -> Option<BundleValue> {
        self.entries.remove(key)
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    pub fn put_value(&mut self, key: impl Into<String>, value: BundleValue) {
        self.entries.insert(key.into(), value);
    }

    pub fn get_value(&self, key: &str) -> Option<&BundleValue> {
        self.entries.get(key)
    }

    pub fn put_all(&mut self, other: &Bundle) {
        for (k, v) in &other.entries {
            self.entries.insert(k.clone(), v.clone());
        }
    }

    pub fn put_string(&mut self, key: impl Into<String>, value: impl Into<String>) {
        self.entries
            .insert(key.into(), BundleValue::String(value.into()));
    }

    pub fn get_string(&self, key: &str) -> Option<&str> {
        match self.entries.get(key) {
            Some(BundleValue::String(s)) => Some(s.as_str()),
            _ => None,
        }
    }

    pub fn put_int(&mut self, key: impl Into<String>, value: i32) {
        self.entries.insert(key.into(), BundleValue::Int(value));
    }

    pub fn get_int(&self, key: &str) -> Option<i32> {
        match self.entries.get(key) {
            Some(BundleValue::Int(v)) => Some(*v),
            _ => None,
        }
    }

    pub fn put_long(&mut self, key: impl Into<String>, value: i64) {
        self.entries.insert(key.into(), BundleValue::Long(value));
    }

    pub fn get_long(&self, key: &str) -> Option<i64> {
        match self.entries.get(key) {
            Some(BundleValue::Long(v)) => Some(*v),
            _ => None,
        }
    }

    pub fn put_float(&mut self, key: impl Into<String>, value: f32) {
        self.entries.insert(key.into(), BundleValue::Float(value));
    }

    pub fn get_float(&self, key: &str) -> Option<f32> {
        match self.entries.get(key) {
            Some(BundleValue::Float(v)) => Some(*v),
            _ => None,
        }
    }

    pub fn put_bool(&mut self, key: impl Into<String>, value: bool) {
        self.entries.insert(key.into(), BundleValue::Bool(value));
    }

    pub fn get_bool(&self, key: &str) -> Option<bool> {
        match self.entries.get(key) {
            Some(BundleValue::Bool(v)) => Some(*v),
            _ => None,
        }
    }

    pub fn put_bytes(&mut self, key: impl Into<String>, value: impl Into<Vec<u8>>) {
        self.entries
            .insert(key.into(), BundleValue::Bytes(value.into()));
    }

    pub fn get_bytes(&self, key: &str) -> Option<&[u8]> {
        match self.entries.get(key) {
            Some(BundleValue::Bytes(b)) => Some(b.as_slice()),
            _ => None,
        }
    }
}
