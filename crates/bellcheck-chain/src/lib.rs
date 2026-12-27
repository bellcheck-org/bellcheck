//! Chain mode: read a deployed contract's spec over Stellar RPC and check it.
//!
//! The only network calls are JSON-RPC `getLedgerEntries` calls to the RPC URL
//! given by the user. The contract instance entry gives the Wasm hash (or an
//! external reference or Stellar Asset executable). The code entry gives the
//! Wasm. The `contractspecv0` custom section gives the function spec.

use std::io::Cursor;

use serde_json::{json, Value};
use stellar_strkey::Contract;
use stellar_xdr::{
    ContractCodeEntry, ContractDataDurability, ContractExecutable, ContractId, Hash,
    LedgerEntryData, LedgerKey, LedgerKeyContractCode, LedgerKeyContractData, Limited, Limits,
    ReadXdr, ScAddress, ScContractInstance, ScSpecEntry, ScSpecTypeDef, ScVal, WriteXdr,
};

use bellcheck_core::rules::bell002c_chain_plain_address_destination::{
    check_spec, SpecFunction, SpecInput,
};
use bellcheck_core::{Finding, Project};

/// Errors from chain mode.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The contract ID is not a valid `C...` strkey.
    #[error("invalid contract ID: {message}")]
    InvalidContractId {
        /// Parser message.
        message: String,
    },
    /// The RPC endpoint returned a JSON-RPC error or an unusable response.
    #[error("RPC error: {message}")]
    Rpc {
        /// Error text.
        message: String,
    },
    /// The HTTP request failed.
    #[error("RPC request failed: {message}")]
    Http {
        /// Error text.
        message: String,
    },
    /// XDR decoding or encoding failed.
    #[error("XDR error: {message}")]
    Xdr {
        /// Error text.
        message: String,
    },
    /// The contract has no instance entry on this network.
    #[error("contract {contract_id} not found on this RPC endpoint")]
    NotFound {
        /// Contract ID.
        contract_id: String,
    },
    /// The contract executable is not Wasm and is not an external reference.
    #[error("contract {contract_id} uses {executable}; there is no Wasm spec to check")]
    UnsupportedExecutable {
        /// Contract ID.
        contract_id: String,
        /// Executable kind.
        executable: String,
    },
    /// The Wasm has no `contractspecv0` section or the section is malformed.
    #[error("contract spec error: {message}")]
    Spec {
        /// Error text.
        message: String,
    },
}

/// Result of reading a deployed contract: its Wasm hash and Wasm bytes.
#[derive(Debug, Clone)]
pub struct FetchedContract {
    /// Lower-case hex Wasm hash.
    pub wasm_hash: String,
    /// Wasm bytecode.
    pub wasm: Vec<u8>,
    /// How the instance names its executable, for the report notes.
    pub executable: String,
}

/// A JSON-RPC client for one Stellar RPC URL.
pub struct RpcClient {
    url: String,
    agent: ureq::Agent,
}

impl RpcClient {
    /// Build a client for `url`, for example `https://soroban-testnet.stellar.org`.
    pub fn new(url: &str) -> Self {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(std::time::Duration::from_secs(30)))
            .build()
            .into();
        RpcClient {
            url: url.to_string(),
            agent,
        }
    }

    fn get_ledger_entry(&self, key: LedgerKey) -> Result<Option<LedgerEntryData>, Error> {
        // Stellar RPC returns each entry's `xdr` field as base64 LedgerEntryData.
        let key_xdr = key
            .to_xdr_base64(Limits::none())
            .map_err(|err| Error::Xdr {
                message: err.to_string(),
            })?;
        let request = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "getLedgerEntries",
            "params": { "keys": [key_xdr] }
        });
        let mut response = self
            .agent
            .post(&self.url)
            .send_json(&request)
            .map_err(|err| Error::Http {
                message: err.to_string(),
            })?;
        let body: Value = response.body_mut().read_json().map_err(|err| Error::Rpc {
            message: format!("could not read response JSON: {err}"),
        })?;
        if let Some(error) = body.get("error") {
            return Err(Error::Rpc {
                message: error.to_string(),
            });
        }
        let xdr = body
            .get("result")
            .and_then(|result| result.get("entries"))
            .and_then(|entries| entries.as_array())
            .and_then(|entries| entries.first())
            .and_then(|entry| entry.get("xdr"))
            .and_then(|xdr| xdr.as_str());
        let Some(xdr) = xdr else {
            return Ok(None);
        };
        let data =
            LedgerEntryData::from_xdr_base64(xdr, Limits::none()).map_err(|err| Error::Xdr {
                message: err.to_string(),
            })?;
        Ok(Some(data))
    }

    /// Read the contract instance entry and the Wasm code entry for `contract_id`.
    pub fn fetch_contract(&self, contract_id: &str) -> Result<FetchedContract, Error> {
        fetch_contract_with(contract_id, |key| self.get_ledger_entry(key))
    }
}

fn fetch_contract_with<F>(contract_id: &str, get_entry: F) -> Result<FetchedContract, Error>
where
    F: Fn(LedgerKey) -> Result<Option<LedgerEntryData>, Error>,
{
    let contract: Contract = contract_id
        .parse()
        .map_err(
            |err: stellar_strkey::DecodeError| Error::InvalidContractId {
                message: err.to_string(),
            },
        )?;
    let key = LedgerKey::ContractData(LedgerKeyContractData {
        contract: ScAddress::Contract(ContractId(Hash(contract.0))),
        key: ScVal::LedgerKeyContractInstance,
        durability: ContractDataDurability::Persistent,
    });
    let entry = get_entry(key)?.ok_or_else(|| Error::NotFound {
        contract_id: contract_id.to_string(),
    })?;
    let LedgerEntryData::ContractData(data) = entry else {
        return Err(Error::Rpc {
            message: "instance entry is not contract data".to_string(),
        });
    };
    let ScVal::ContractInstance(ScContractInstance { executable, .. }) = data.val else {
        return Err(Error::Rpc {
            message: "contract data value is not a contract instance".to_string(),
        });
    };
    let (hash, executable_kind) = match executable {
        ContractExecutable::Wasm(hash) => (hash, "Wasm".to_string()),
        ContractExecutable::StellarAsset => {
            return Err(Error::UnsupportedExecutable {
                contract_id: contract_id.to_string(),
                executable: "the built-in Stellar Asset Contract".to_string(),
            });
        }
        ContractExecutable::ExternalRef(reference) => {
            let ScAddress::Contract(ContractId(Hash(owner))) = &reference.executable_owner else {
                return Err(Error::UnsupportedExecutable {
                    contract_id: contract_id.to_string(),
                    executable: "an external executable reference owned by a non-contract address"
                        .to_string(),
                });
            };
            let tag_key = LedgerKey::ContractData(LedgerKeyContractData {
                contract: reference.executable_owner.clone(),
                key: ScVal::ExecutableTag(reference.tag.clone()),
                durability: ContractDataDurability::Persistent,
            });
            let tag_entry = get_entry(tag_key)?.ok_or_else(|| Error::Rpc {
                message: "external executable reference entry not found".to_string(),
            })?;
            let LedgerEntryData::ContractData(tag_data) = tag_entry else {
                return Err(Error::Rpc {
                    message: "reference entry is not contract data".to_string(),
                });
            };
            let ScVal::Bytes(bytes) = tag_data.val else {
                return Err(Error::Rpc {
                    message: "reference entry does not hold a Wasm hash".to_string(),
                });
            };
            let Ok(hash_bytes) = <[u8; 32]>::try_from(bytes.as_slice()) else {
                return Err(Error::Rpc {
                    message: "reference entry does not hold a 32-byte Wasm hash".to_string(),
                });
            };
            let owner_id = Contract(*owner).to_string();
            (
                Hash(hash_bytes),
                format!("ExternalRef from owner {owner_id}"),
            )
        }
    };
    let wasm_hash = hex(&hash.0);
    let code_key = LedgerKey::ContractCode(LedgerKeyContractCode { hash });
    let code_entry = get_entry(code_key)?.ok_or_else(|| Error::Rpc {
        message: "contract code entry not found".to_string(),
    })?;
    let LedgerEntryData::ContractCode(ContractCodeEntry { code, .. }) = code_entry else {
        return Err(Error::Rpc {
            message: "code entry is not contract code".to_string(),
        });
    };
    Ok(FetchedContract {
        wasm_hash,
        wasm: code.to_vec(),
        executable: executable_kind,
    })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Read the raw `contractspecv0` custom section bytes from Wasm bytecode.
pub fn raw_spec_from_wasm(wasm: &[u8]) -> Result<Vec<u8>, Error> {
    if wasm.len() < 8 || &wasm[0..4] != b"\0asm" {
        return Err(Error::Spec {
            message: "file is not Wasm bytecode".to_string(),
        });
    }
    let mut pos = 8usize;
    while pos < wasm.len() {
        let id = wasm[pos];
        pos += 1;
        let size = read_leb_u32(wasm, &mut pos)? as usize;
        let end = pos
            .checked_add(size)
            .filter(|end| *end <= wasm.len())
            .ok_or_else(|| Error::Spec {
                message: "Wasm section extends past the end of the file".to_string(),
            })?;
        if id == 0 {
            let mut name_pos = pos;
            let name_len = read_leb_u32(wasm, &mut name_pos)? as usize;
            let name_end = name_pos
                .checked_add(name_len)
                .filter(|name_end| *name_end <= end)
                .ok_or_else(|| Error::Spec {
                    message: "malformed custom section name".to_string(),
                })?;
            if &wasm[name_pos..name_end] == b"contractspecv0" {
                return Ok(wasm[name_end..end].to_vec());
            }
        }
        pos = end;
    }
    Err(Error::Spec {
        message: "no contractspecv0 custom section found".to_string(),
    })
}

fn read_leb_u32(wasm: &[u8], pos: &mut usize) -> Result<u32, Error> {
    let mut value = 0u32;
    let mut shift = 0u32;
    loop {
        let byte = *wasm.get(*pos).ok_or_else(|| Error::Spec {
            message: "unexpected end of Wasm while reading a length".to_string(),
        })?;
        *pos += 1;
        value |= u32::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Ok(value);
        }
        shift += 7;
        if shift >= 35 {
            return Err(Error::Spec {
                message: "Wasm length is too long".to_string(),
            });
        }
    }
}

/// Decode the `contractspecv0` entries from Wasm bytecode.
pub fn spec_from_wasm(wasm: &[u8]) -> Result<Vec<ScSpecEntry>, Error> {
    let raw = raw_spec_from_wasm(wasm)?;
    let mut limited = Limited::new(
        Cursor::new(raw),
        Limits {
            depth: 500,
            len: 16 * 1024 * 1024,
        },
    );
    ScSpecEntry::read_xdr_iter(&mut limited)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|err| Error::Spec {
            message: format!("could not decode contract spec: {err}"),
        })
}

/// Keep only the function entries that the chain rule reads.
pub fn spec_functions(entries: &[ScSpecEntry]) -> Vec<SpecFunction> {
    entries
        .iter()
        .filter_map(|entry| match entry {
            ScSpecEntry::FunctionV0(function) => Some(SpecFunction {
                name: function.name.0.to_utf8_string_lossy(),
                inputs: function
                    .inputs
                    .iter()
                    .map(|input| SpecInput {
                        name: input.name.to_utf8_string_lossy(),
                        is_plain_address: matches!(input.type_, ScSpecTypeDef::Address),
                        is_muxed_address: matches!(input.type_, ScSpecTypeDef::MuxedAddress),
                    })
                    .collect(),
            }),
            _ => None,
        })
        .collect()
}

/// Fetch a deployed contract and run BELL002C on its spec.
pub fn check_contract(
    rpc: &RpcClient,
    contract_id: &str,
    source: Option<&Project>,
) -> Result<(FetchedContract, Vec<Finding>, usize), Error> {
    let fetched = rpc.fetch_contract(contract_id)?;
    let (findings, function_count) = check_wasm(&fetched.wasm, contract_id, source)?;
    Ok((fetched, findings, function_count))
}

/// Run BELL002C on local Wasm bytes, with no network access.
pub fn check_wasm(
    wasm: &[u8],
    label: &str,
    source: Option<&Project>,
) -> Result<(Vec<Finding>, usize), Error> {
    let entries = spec_from_wasm(wasm)?;
    let functions = spec_functions(&entries);
    let function_count = functions.len();
    let findings = check_spec(label, &functions, source);
    Ok((findings, function_count))
}

#[cfg(test)]
mod tests {
    use super::*;
    use stellar_xdr::{
        BytesM, ContractCodeEntryExt, ContractDataEntry, ContractExecutableExternalRef,
        ExtensionPoint, ScBytes, ScSpecFunctionInputV0, ScSpecFunctionV0, ScSpecTypeDef, ScString,
        StringM, VecM,
    };

    fn wasm_with_spec(functions: &[(&str, &[(&str, ScSpecTypeDef)])]) -> Vec<u8> {
        let entries: Vec<ScSpecEntry> = functions
            .iter()
            .map(|(name, inputs)| {
                let inputs: Vec<ScSpecFunctionInputV0> = inputs
                    .iter()
                    .map(|(name, type_)| ScSpecFunctionInputV0 {
                        doc: StringM::default(),
                        name: name.as_bytes().to_vec().try_into().expect("input name"),
                        type_: type_.clone(),
                    })
                    .collect();
                ScSpecEntry::FunctionV0(ScSpecFunctionV0 {
                    doc: StringM::default(),
                    name: name.as_bytes().to_vec().try_into().expect("function name"),
                    inputs: inputs.try_into().expect("inputs"),
                    outputs: VecM::default(),
                })
            })
            .collect();
        let mut spec = Vec::new();
        for entry in entries {
            spec.extend(entry.to_xdr(Limits::none()).expect("encode spec"));
        }
        wasm_with_custom_section("contractspecv0", &spec)
    }

    fn wasm_with_custom_section(name: &str, payload: &[u8]) -> Vec<u8> {
        let mut section = Vec::new();
        section.push(name.len() as u8);
        section.extend_from_slice(name.as_bytes());
        section.extend_from_slice(payload);
        let mut wasm = b"\0asm\x01\0\0\0".to_vec();
        wasm.push(0);
        wasm.push(section.len() as u8);
        wasm.extend_from_slice(&section);
        wasm
    }

    #[test]
    fn reads_the_contract_spec_section() {
        let wasm = wasm_with_custom_section("contractspecv0", &[1, 2, 3]);
        assert_eq!(raw_spec_from_wasm(&wasm).expect("spec"), vec![1, 2, 3]);
    }

    #[test]
    fn skips_other_custom_sections() {
        let mut wasm = wasm_with_custom_section("other", &[9, 9]);
        let spec = wasm_with_custom_section("contractspecv0", &[4, 5]);
        wasm.extend_from_slice(&spec[8..]);
        assert_eq!(raw_spec_from_wasm(&wasm).expect("spec"), vec![4, 5]);
    }

    #[test]
    fn reports_a_missing_spec_section() {
        let wasm = wasm_with_custom_section("other", &[9, 9]);
        assert!(matches!(raw_spec_from_wasm(&wasm), Err(Error::Spec { .. })));
    }

    #[test]
    fn rejects_a_bad_contract_id() {
        let rpc = RpcClient::new("http://127.0.0.1:1");
        assert!(matches!(
            rpc.fetch_contract("not-a-contract"),
            Err(Error::InvalidContractId { .. })
        ));
    }

    #[test]
    fn reads_a_spec_and_runs_bell002c() {
        let wasm = wasm_with_spec(&[
            (
                "deposit",
                &[
                    ("to", ScSpecTypeDef::Address),
                    ("amount", ScSpecTypeDef::I128),
                ],
            ),
            ("amount", &[("to", ScSpecTypeDef::Address)]),
        ]);
        let (findings, function_count) = check_wasm(&wasm, "local.wasm", None).expect("check wasm");
        assert_eq!(function_count, 2);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].rule_id, "BELL002C");
        assert!(findings[0].message.contains("`deposit`"));
        assert!(findings[0].message.contains("local.wasm"));
    }

    #[test]
    fn resolves_an_external_executable_reference() {
        let contract_id = Contract([1u8; 32]).to_string();
        let owner_address = ScAddress::Contract(ContractId(Hash([2u8; 32])));
        let owner_id = Contract([2u8; 32]).to_string();
        let tag: ScString = b"bell002_broken".to_vec().try_into().expect("tag");
        let wasm_hash = Hash([9u8; 32]);
        let code = b"\0asm\x01\0\0\0".to_vec();
        let fetched = fetch_contract_with(&contract_id, |key| match &key {
            LedgerKey::ContractCode(code_key) if code_key.hash == wasm_hash => {
                Ok(Some(LedgerEntryData::ContractCode(ContractCodeEntry {
                    ext: ContractCodeEntryExt::V0,
                    hash: wasm_hash.clone(),
                    code: code.clone().try_into().expect("code"),
                })))
            }
            LedgerKey::ContractData(data_key)
                if data_key.key == ScVal::LedgerKeyContractInstance =>
            {
                Ok(Some(LedgerEntryData::ContractData(ContractDataEntry {
                    ext: ExtensionPoint::V0,
                    contract: ScAddress::Contract(ContractId(Hash([1u8; 32]))),
                    key: ScVal::LedgerKeyContractInstance,
                    durability: ContractDataDurability::Persistent,
                    val: ScVal::ContractInstance(ScContractInstance {
                        executable: ContractExecutable::ExternalRef(
                            ContractExecutableExternalRef {
                                executable_owner: owner_address.clone(),
                                tag: tag.clone(),
                            },
                        ),
                        storage: None,
                    }),
                })))
            }
            LedgerKey::ContractData(data_key)
                if data_key.key == ScVal::ExecutableTag(tag.clone()) =>
            {
                Ok(Some(LedgerEntryData::ContractData(ContractDataEntry {
                    ext: ExtensionPoint::V0,
                    contract: owner_address.clone(),
                    key: ScVal::ExecutableTag(tag.clone()),
                    durability: ContractDataDurability::Persistent,
                    val: ScVal::Bytes(ScBytes(BytesM::try_from(vec![9u8; 32]).expect("hash"))),
                })))
            }
            _ => Ok(None),
        })
        .expect("fetch");
        assert_eq!(fetched.wasm, code);
        assert_eq!(fetched.wasm_hash, hex(&[9u8; 32]));
        assert_eq!(
            fetched.executable,
            format!("ExternalRef from owner {owner_id}")
        );
    }
}
