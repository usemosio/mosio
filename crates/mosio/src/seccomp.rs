//! `mosio internal seccomp-profile`: Docker's default seccomp profile plus the four syscalls Chromium's sandbox
//! needs in the Hub container and the GPU image test. Every other rule of the default profile stays.

use serde_json::{Value, json};
use std::path::Path;

const NS: [&str; 4] = ["clone", "clone3", "unshare", "setns"];

#[derive(Debug, thiserror::Error)]
pub(crate) enum SeccompError {
    #[error("cannot read {0}: {1}")]
    Read(String, std::io::Error),
    #[error("not valid JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("the profile has no \"syscalls\" array")]
    Shape,
}

/// Drop the capability- and arch-conditioned rules for the four, then allow them plainly.
pub(crate) fn chromium_profile(mut profile: Value) -> Result<Value, SeccompError> {
    let syscalls = profile.get_mut("syscalls").and_then(Value::as_array_mut).ok_or(SeccompError::Shape)?;
    syscalls
        .retain(|g| !g.get("names").and_then(Value::as_array).is_some_and(|n| n.iter().filter_map(Value::as_str).any(|s| NS.contains(&s))));
    syscalls.push(json!({
        "names": ["clone", "clone3", "setns", "unshare"],
        "action": "SCMP_ACT_ALLOW",
        "comment": "Chromium's sandbox: user, pid and net namespaces for an unprivileged user (no CAP_SYS_ADMIN)",
    }));
    Ok(profile)
}

/// Read DEFAULT.json and write the profile to stdout.
pub(crate) fn run(default_json: &Path) -> Result<(), SeccompError> {
    let text = std::fs::read_to_string(default_json).map_err(|e| SeccompError::Read(default_json.display().to_string(), e))?;
    let out = chromium_profile(serde_json::from_str(&text)?)?;
    println!("{}", serde_json::to_string_pretty(&out)?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adds_the_four_syscalls_and_changes_nothing_else() {
        let input = json!({
            "defaultAction": "SCMP_ACT_ERRNO",
            "archMap": [{"architecture": "SCMP_ARCH_X86_64", "subArchitectures": []}],
            "syscalls": [
                {"names": ["read", "write"], "action": "SCMP_ACT_ALLOW"},
                {"names": ["clone"], "action": "SCMP_ACT_ALLOW", "excludes": {"caps": ["CAP_SYS_ADMIN"]}},
                {"names": ["unshare", "setns", "clone3"], "action": "SCMP_ACT_ALLOW", "includes": {"caps": ["CAP_SYS_ADMIN"]}},
            ],
        });
        let out = chromium_profile(input.clone()).unwrap();
        assert_eq!(out["defaultAction"], input["defaultAction"]);
        assert_eq!(out["archMap"], input["archMap"]);
        let sys = out["syscalls"].as_array().unwrap();
        assert_eq!(sys.len(), 2);
        assert_eq!(sys[0], input["syscalls"][0]);
        assert_eq!(sys[1]["names"], json!(["clone", "clone3", "setns", "unshare"]));
        assert_eq!(sys[1]["action"], "SCMP_ACT_ALLOW");
        assert!(sys[1].get("includes").is_none() && sys[1].get("excludes").is_none());
        assert!(matches!(chromium_profile(json!({})), Err(SeccompError::Shape)));
    }
}
