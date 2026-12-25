//! Each IndexedDB record holds a 96-bit IV followed by AES-GCM ciphertext and its authentication tag.

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::platform::{Secret, SecretStore};
use au_contracts::rt::BoxFut;
use js_sys::{Array, Reflect, Uint8Array};
use wasm_bindgen::prelude::*;
use web_sys::{AesGcmParams, AesKeyGenParams, Crypto, CryptoKey};

use super::{browser_error, indexed};

const IV_LEN: usize = 12;
const TAG_LEN: usize = 16;

#[derive(Clone, Copy, Default)]
pub struct WebSecrets;

fn validate(name: &str) -> Result<(), CoreError> {
    if name.is_empty() || name.len() > 512 || name.chars().any(char::is_control) {
        return Err(CoreError::new(ErrorCode::InvalidInput, "the secret key is not valid"));
    }
    Ok(())
}

fn corrupt() -> CoreError {
    CoreError::new(ErrorCode::Corrupt, "the stored credential could not be authenticated")
}

fn crypto() -> Result<Crypto, CoreError> {
    let crypto = Reflect::get(&js_sys::global(), &"crypto".into())
        .map_err(browser_error)?
        .dyn_into::<Crypto>()
        .map_err(|_| CoreError::new(ErrorCode::Unsupported, "Web Crypto is unavailable"))?;
    if Reflect::get(&crypto, &"subtle".into())
        .map_err(browser_error)?
        .is_null_or_undefined()
    {
        return Err(CoreError::new(
            ErrorCode::Unsupported,
            "Web Crypto needs a secure context",
        ));
    }
    Ok(crypto)
}

async fn key(crypto: &Crypto, create: bool) -> Result<CryptoKey, CoreError> {
    let mut stored = indexed::read("keys", "aes").await?;
    if stored.is_undefined() && create {
        let usages = Array::of2(&"encrypt".into(), &"decrypt".into());
        let generated = crypto
            .subtle()
            .generate_key_with_object(&AesKeyGenParams::new("AES-GCM", 256), false, &usages)
            .map_err(browser_error)?
            .await
            .map_err(browser_error)?;
        stored = indexed::install_key(&generated).await?;
    }
    let key = stored.dyn_into::<CryptoKey>().map_err(|_| corrupt())?;
    if key.extractable() {
        return Err(corrupt());
    }
    Ok(key)
}

fn params(name: &str, iv: &[u8]) -> AesGcmParams {
    let params = AesGcmParams::new_with_u8_array("AES-GCM", &Uint8Array::from(iv));
    params.set_additional_data_u8_array(&Uint8Array::from(name.as_bytes()));
    params
}

impl SecretStore for WebSecrets {
    fn get<'a>(&'a self, name: &'a str) -> BoxFut<'a, Result<Option<Secret>, CoreError>> {
        Box::pin(async move {
            validate(name)?;
            let row = indexed::read("secrets", name).await?;
            if row.is_undefined() {
                return Ok(None);
            }
            let row = row.dyn_into::<Uint8Array>().map_err(|_| corrupt())?.to_vec();
            if row.len() < IV_LEN + TAG_LEN {
                return Err(corrupt());
            }
            let (iv, ciphertext) = row.split_at(IV_LEN);
            let crypto = crypto()?;
            let key = key(&crypto, false).await?;
            let bytes = crypto
                .subtle()
                .decrypt_with_object_and_u8_array(&params(name, iv), &key, ciphertext)
                .map_err(|_| corrupt())?
                .await
                .map_err(|_| corrupt())?;
            let value = String::from_utf8(Uint8Array::new(&bytes).to_vec()).map_err(|_| corrupt())?;
            Ok(Some(Secret::new(value)))
        })
    }

    fn set<'a>(&'a self, name: &'a str, value: &'a Secret) -> BoxFut<'a, Result<(), CoreError>> {
        Box::pin(async move {
            validate(name)?;
            let crypto = crypto()?;
            let key = key(&crypto, true).await?;
            let mut record = vec![0; IV_LEN];
            crypto
                .get_random_values_with_u8_array(&mut record)
                .map_err(browser_error)?;
            let ciphertext = crypto
                .subtle()
                .encrypt_with_object_and_u8_array(&params(name, &record), &key, value.expose().as_bytes())
                .map_err(browser_error)?
                .await
                .map_err(browser_error)?;
            record.extend(Uint8Array::new(&ciphertext).to_vec());
            indexed::replace("secrets", name, &Uint8Array::from(record.as_slice())).await?;
            Ok(())
        })
    }

    fn delete<'a>(&'a self, name: &'a str) -> BoxFut<'a, Result<(), CoreError>> {
        Box::pin(async move {
            validate(name)?;
            indexed::delete("secrets", name).await?;
            Ok(())
        })
    }
}
