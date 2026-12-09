use std::ffi::OsString;

pub fn var_os(name: &str) -> Option<OsString> {
    let haunt = name
        .strip_prefix("POLTERWARE_")
        .map(|suffix| format!("HAUNT_{suffix}"));
    haunt
        .as_deref()
        .and_then(std::env::var_os)
        .or_else(|| std::env::var_os(name))
}

pub fn var(name: &str) -> Result<String, std::env::VarError> {
    let value = var_os(name).ok_or_else(|| std::env::VarError::NotPresent)?;
    value.into_string().map_err(std::env::VarError::NotUnicode)
}
