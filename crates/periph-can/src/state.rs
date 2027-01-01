//! State encoding.

use serde::{Serialize, de::DeserializeOwned};
use sim_periph::StateError;

pub fn save<T: Serialize>(state: &T) -> Vec<u8> {
    // Encoding plain data into a vector has no failing case.
    postcard::to_stdvec(state).unwrap_or_default()
}

pub fn load<T: DeserializeOwned>(
    bytes: &[u8],
    valid: impl FnOnce(&T) -> bool,
) -> Result<T, StateError> {
    match postcard::take_from_bytes::<T>(bytes) {
        Ok((state, [])) if valid(&state) => Ok(state),
        Ok((_, [])) => Err(StateError("inconsistent content".into())),
        Ok(_) => Err(StateError("trailing bytes".into())),
        Err(e) => Err(StateError(e.to_string())),
    }
}
