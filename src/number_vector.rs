use serde::{Deserialize, Deserializer, Serialize};
use std::{ops::Deref, sync::Arc};

pub const MAX_LEN: usize = 64;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(transparent)]
pub struct NumberVector(Arc<[f64]>);

impl NumberVector {
    pub fn new(values: Vec<f64>) -> Result<Self, String> {
        Self::validate(&values)?;
        Ok(Self(values.into()))
    }

    pub(crate) fn from_slice(values:&[f64])->Result<Self,String>{
        Self::validate(values)?;
        Ok(Self(Arc::from(values)))
    }

    fn validate(values:&[f64])->Result<(),String>{
        if values.len() > MAX_LEN {
            return Err("Vector length limit (64)".into());
        }
        if values.iter().any(|v| !v.is_finite() || v.abs() > 1e15) {
            return Err("Vector numeric range exceeded".into());
        }
        Ok(())
    }

    pub(crate) fn shares_storage(&self,other:&Self)->bool{Arc::ptr_eq(&self.0,&other.0)}

    pub fn same_bits(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || self.len() == other.len() &&
            self.iter().zip(other.iter()).all(|(a, b)| a.to_bits() == b.to_bits())
    }
}

impl Deref for NumberVector {
    type Target = [f64];
    fn deref(&self) -> &[f64] { &self.0 }
}

impl<'de> Deserialize<'de> for NumberVector {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Self::new(Vec::<f64>::deserialize(d)?).map_err(serde::de::Error::custom)
    }
}
