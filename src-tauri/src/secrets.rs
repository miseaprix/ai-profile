//! API keys, one private file each.
use crate::envfile::plain;
use crate::error::{Error, Result, err};
use crate::launch::create_private_dir;
use crate::profile::{Paths, write_private};

pub fn write(paths: &Paths, profile: &str, id: &str, key: &str) -> Result<()> {
    let key = key.trim();
    if !plain(key) {
        return err("gateway_token", "");
    }
    let file = paths.secret(profile, id);
    create_private_dir(file.parent().unwrap_or(&file))?;
    write_private(&file, key.as_bytes())
}

pub fn read(paths: &Paths, profile: &str, id: &str) -> Result<String> {
    std::fs::read_to_string(paths.secret(profile, id)).map_err(|_| Error::new("secret_missing", id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::testing::*;
    use crate::profile::{Config, Harness, Kind, Secret, Store};
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn one_key_serves_both_harnesses() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        let mut s = Store::load(&p).unwrap();
        s.insert_profile(profile("compagnie", "Compagnie")).unwrap();
        s.profile_mut("compagnie").unwrap().secrets.push(Secret { id: "cle".into(), name: "CompagnieGPT".into() });
        let gateway = |id: &str, harness| Config {
            profile: "compagnie".into(),
            harness,
            kind: Kind::Gateway,
            base_url: Some("https://gw.test".into()),
            secret: Some("cle".into()),
            model: Some("m1".into()),
            ..config(&p, id, id)
        };
        s.insert(gateway("compagnie", Harness::Claude)).unwrap();
        s.insert(gateway("compagnie-codex", Harness::Codex)).unwrap();
        let env = |id: &str| crate::launch::gateway_env(&p, s.get(id).unwrap());
        assert_eq!(env("compagnie").err().unwrap().code, "secret_missing");
        write(&p, "compagnie", "cle", " SECRET\n").unwrap();
        for id in ["compagnie", "compagnie-codex"] {
            let e = env(id).unwrap().unwrap();
            assert_eq!((e.base_url.as_str(), e.token.as_str(), e.model.as_deref()), ("https://gw.test", "SECRET", Some("m1")));
        }
        assert!(env("default").unwrap().is_none());
        assert_eq!(std::fs::metadata(p.secret("compagnie", "cle")).unwrap().permissions().mode() & 0o777, 0o600);
        for bad in ["", "a b", "a'b", "a\"b", "a\nb"] {
            assert_eq!(write(&p, "compagnie", "cle", bad).unwrap_err().code, "gateway_token", "{bad:?}");
        }
        assert_eq!(read(&p, "compagnie", "cle").unwrap(), "SECRET");
    }
}
