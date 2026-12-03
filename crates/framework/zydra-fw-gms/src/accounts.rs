//! Per-instance isolated `AccountManagerStub` and `GoogleSignInStub`.

use crate::encoding::{base64url_encode, derive_deterministic_bytes};
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use zydra_types::{InstanceId, ZydraError, ZydraResult};

pub const GOOGLE_ACCOUNT_TYPE: &str = "com.google";

/// Mock Android account stored in [`AccountManagerStub`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AndroidAccount {
    pub name: String,
    pub account_type: String,
    pub auth_tokens: BTreeMap<String, String>,
    pub user_data: BTreeMap<String, String>,
}

/// Clean-room `android.accounts.AccountManager` isolated per Zydra instance.
pub struct AccountManagerStub {
    instance_id: InstanceId,
    accounts: RwLock<BTreeMap<(String, String), AndroidAccount>>,
}

impl AccountManagerStub {
    pub fn new(instance_id: InstanceId) -> Self {
        Self {
            instance_id,
            accounts: RwLock::new(BTreeMap::new()),
        }
    }

    pub fn instance_id(&self) -> &InstanceId {
        &self.instance_id
    }

    pub fn add_account(
        &self,
        name: impl Into<String>,
        account_type: impl Into<String>,
    ) -> ZydraResult<AndroidAccount> {
        let name = name.into();
        let account_type = account_type.into();
        if name.trim().is_empty() || account_type.trim().is_empty() {
            return Err(ZydraError::Usage(
                "account name and account_type must not be empty".into(),
            ));
        }
        let account = AndroidAccount {
            name: name.clone(),
            account_type: account_type.clone(),
            auth_tokens: BTreeMap::new(),
            user_data: BTreeMap::new(),
        };
        self.accounts
            .write()
            .insert((account_type, name), account.clone());
        Ok(account)
    }

    pub fn remove_account(&self, name: &str, account_type: &str) -> bool {
        self.accounts
            .write()
            .remove(&(account_type.to_string(), name.to_string()))
            .is_some()
    }

    pub fn get_accounts(&self) -> Vec<AndroidAccount> {
        self.accounts.read().values().cloned().collect()
    }

    pub fn get_accounts_by_type(&self, account_type: &str) -> Vec<AndroidAccount> {
        self.accounts
            .read()
            .values()
            .filter(|a| a.account_type == account_type)
            .cloned()
            .collect()
    }

    pub fn set_auth_token(
        &self,
        name: &str,
        account_type: &str,
        token_type: &str,
        token: impl Into<String>,
    ) -> ZydraResult<()> {
        let mut guard = self.accounts.write();
        let acct = guard
            .get_mut(&(account_type.to_string(), name.to_string()))
            .ok_or_else(|| {
                ZydraError::NotFound(format!("account {name} ({account_type}) not found"))
            })?;
        acct.auth_tokens.insert(token_type.to_string(), token.into());
        Ok(())
    }

    pub fn peek_auth_token(
        &self,
        name: &str,
        account_type: &str,
        token_type: &str,
    ) -> Option<String> {
        self.accounts
            .read()
            .get(&(account_type.to_string(), name.to_string()))
            .and_then(|a| a.auth_tokens.get(token_type).cloned())
    }

    /// Return an existing cached auth token or issue a deterministic instance-scoped mock OAuth token.
    pub fn get_or_issue_auth_token(
        &self,
        name: &str,
        account_type: &str,
        token_type: &str,
    ) -> ZydraResult<String> {
        let mut guard = self.accounts.write();
        let acct = guard
            .get_mut(&(account_type.to_string(), name.to_string()))
            .ok_or_else(|| {
                ZydraError::NotFound(format!("account {name} ({account_type}) not found"))
            })?;
        if let Some(existing) = acct.auth_tokens.get(token_type) {
            return Ok(existing.clone());
        }
        let bytes = derive_deterministic_bytes(
            &[
                b"zydra-oauth",
                self.instance_id.as_str().as_bytes(),
                account_type.as_bytes(),
                name.as_bytes(),
                token_type.as_bytes(),
            ],
            36,
        );
        let token = format!("ya29.zydra_{}", base64url_encode(&bytes));
        acct.auth_tokens.insert(token_type.to_string(), token.clone());
        Ok(token)
    }

    pub fn invalidate_auth_token(&self, account_type: &str, auth_token: &str) {
        let mut guard = self.accounts.write();
        for acct in guard.values_mut() {
            if acct.account_type == account_type {
                acct.auth_tokens.retain(|_, v| v != auth_token);
            }
        }
    }

    pub fn set_user_data(
        &self,
        name: &str,
        account_type: &str,
        key: impl Into<String>,
        value: impl Into<String>,
    ) -> ZydraResult<()> {
        let mut guard = self.accounts.write();
        let acct = guard
            .get_mut(&(account_type.to_string(), name.to_string()))
            .ok_or_else(|| {
                ZydraError::NotFound(format!("account {name} ({account_type}) not found"))
            })?;
        acct.user_data.insert(key.into(), value.into());
        Ok(())
    }

    pub fn get_user_data(&self, name: &str, account_type: &str, key: &str) -> Option<String> {
        self.accounts
            .read()
            .get(&(account_type.to_string(), name.to_string()))
            .and_then(|a| a.user_data.get(key).cloned())
    }
}

/// Request options matching `GoogleSignInOptions`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GoogleSignInOptions {
    pub request_email: bool,
    pub request_id_token_client_id: Option<String>,
    pub request_server_auth_code: bool,
    pub scopes: Vec<String>,
}

/// Signed-in Google account payload matching `GoogleSignInAccount`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GoogleSignInAccount {
    pub id: String,
    pub email: String,
    pub display_name: String,
    pub given_name: Option<String>,
    pub family_name: Option<String>,
    pub photo_url: Option<String>,
    pub id_token: Option<String>,
    pub server_auth_code: Option<String>,
    pub granted_scopes: Vec<String>,
}

#[derive(Default)]
struct GoogleSignInState {
    configured_account: Option<GoogleSignInAccount>,
    signed_in_account: Option<GoogleSignInAccount>,
}

/// Clean-room `GoogleSignInClient` stub isolated per instance.
pub struct GoogleSignInStub {
    instance_id: InstanceId,
    state: RwLock<GoogleSignInState>,
}

impl GoogleSignInStub {
    pub fn new(instance_id: InstanceId) -> Self {
        Self {
            instance_id,
            state: RwLock::new(GoogleSignInState::default()),
        }
    }

    pub fn instance_id(&self) -> &InstanceId {
        &self.instance_id
    }

    /// Configure the mock Google test account available to sign-in flows inside this instance.
    pub fn configure_mock_account(
        &self,
        email: impl Into<String>,
        display_name: impl Into<String>,
    ) -> GoogleSignInAccount {
        let email = email.into();
        let display_name = display_name.into();
        let mut name_parts = display_name.split_whitespace();
        let given_name = name_parts.next().map(ToOwned::to_owned);
        let family_name = name_parts.next().map(ToOwned::to_owned);

        let id_bytes = derive_deterministic_bytes(
            &[
                b"zydra-gsi-sub",
                self.instance_id.as_str().as_bytes(),
                email.as_bytes(),
            ],
            8,
        );
        let numeric_sub = u64::from_be_bytes(id_bytes.try_into().unwrap_or([0; 8]));

        let account = GoogleSignInAccount {
            id: format!("10{numeric_sub:019}"),
            email,
            display_name,
            given_name,
            family_name,
            photo_url: None,
            id_token: None,
            server_auth_code: None,
            granted_scopes: vec!["openid".into(), "email".into(), "profile".into()],
        };
        self.state.write().configured_account = Some(account.clone());
        account
    }

    fn build_id_token(&self, acct: &GoogleSignInAccount, aud: &str) -> String {
        let header = base64url_encode(br#"{"alg":"RS256","typ":"JWT","kid":"zydra-mock"}"#);
        let payload_json = serde_json::json!({
            "iss": "https://accounts.google.com",
            "aud": aud,
            "sub": acct.id,
            "email": acct.email,
            "email_verified": true,
            "name": acct.display_name,
            "instance_id": self.instance_id.as_str(),
        })
        .to_string();
        let payload = base64url_encode(payload_json.as_bytes());
        let sig_bytes = derive_deterministic_bytes(
            &[b"zydra-gsi-sig", header.as_bytes(), payload.as_bytes()],
            32,
        );
        let sig = base64url_encode(&sig_bytes);
        format!("{header}.{payload}.{sig}")
    }

    /// Perform mock interactive Google Sign-In for this instance.
    pub fn sign_in(&self, options: &GoogleSignInOptions) -> ZydraResult<GoogleSignInAccount> {
        let mut guard = self.state.write();
        let mut acct = guard.configured_account.clone().ok_or_else(|| {
            ZydraError::NotFound(format!(
                "no mock Google account configured for instance {}",
                self.instance_id
            ))
        })?;

        for scope in &options.scopes {
            if !acct.granted_scopes.iter().any(|s| s == scope) {
                acct.granted_scopes.push(scope.clone());
            }
        }
        if let Some(client_id) = &options.request_id_token_client_id {
            acct.id_token = Some(self.build_id_token(&acct, client_id));
        }
        if options.request_server_auth_code {
            let code_bytes = derive_deterministic_bytes(
                &[
                    b"zydra-gsi-authcode",
                    self.instance_id.as_str().as_bytes(),
                    acct.email.as_bytes(),
                ],
                24,
            );
            acct.server_auth_code = Some(format!("4/zydra_{}", base64url_encode(&code_bytes)));
        }

        guard.signed_in_account = Some(acct.clone());
        Ok(acct)
    }

    /// Mirrors `GoogleSignInClient.silentSignIn()`, succeeding only if already signed in.
    pub fn silent_sign_in(&self, options: &GoogleSignInOptions) -> Option<GoogleSignInAccount> {
        let is_signed_in = self.state.read().signed_in_account.is_some();
        if !is_signed_in {
            return None;
        }
        self.sign_in(options).ok()
    }

    pub fn last_signed_in_account(&self) -> Option<GoogleSignInAccount> {
        self.state.read().signed_in_account.clone()
    }

    pub fn sign_out(&self) {
        self.state.write().signed_in_account = None;
    }

    pub fn revoke_access(&self) {
        let mut guard = self.state.write();
        guard.signed_in_account = None;
        if let Some(ref mut acct) = guard.configured_account {
            acct.granted_scopes.clear();
            acct.id_token = None;
            acct.server_auth_code = None;
        }
    }
}
