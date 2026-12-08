//! Strips server-generated / volatile fields from a Deployment as returned by the API server,
//! so that only meaningful spec changes produce a new revision.

use serde_json::{Map, Value};

const METADATA_FIELDS: &[&str] = &[
    "uid",
    "resourceVersion",
    "generation",
    "creationTimestamp",
    "managedFields",
    "selfLink",
    "deletionTimestamp",
    "deletionGracePeriodSeconds",
];

const ANNOTATIONS: &[&str] = &[
    "deployment.kubernetes.io/revision",
    "kubectl.kubernetes.io/last-applied-configuration",
];

/// Returns a normalized copy of a Deployment object (JSON representation).
pub fn normalize(mut v: Value) -> Value {
    let Some(obj) = v.as_object_mut() else {
        return v;
    };

    obj.remove("status");
    obj.insert("apiVersion".into(), Value::String("apps/v1".into()));
    obj.insert("kind".into(), Value::String("Deployment".into()));

    if let Some(meta) = obj.get_mut("metadata").and_then(Value::as_object_mut) {
        for f in METADATA_FIELDS {
            meta.remove(*f);
        }
        strip_annotations(meta);
    }

    if let Some(tmeta) = obj
        .get_mut("spec")
        .and_then(|s| s.get_mut("template"))
        .and_then(|t| t.get_mut("metadata"))
        .and_then(Value::as_object_mut)
    {
        tmeta.remove("creationTimestamp");
    }

    v
}

/// Removes volatile annotations and drops the annotations map entirely if it ends up empty.
fn strip_annotations(meta: &mut Map<String, Value>) {
    let empty = match meta.get_mut("annotations") {
        Some(Value::Object(m)) => {
            for k in ANNOTATIONS {
                m.remove(*k);
            }
            m.is_empty()
        }
        Some(Value::Null) => true,
        _ => false,
    };
    if empty {
        meta.remove("annotations");
    }
}

/// Serializes a (normalized) object to YAML. Keys are sorted because `serde_json::Map`
/// is a BTreeMap, which yields stable, diff-friendly output.
pub fn to_yaml(v: &Value) -> anyhow::Result<String> {
    Ok(serde_yaml::to_string(v)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> Value {
        let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
        serde_yaml::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    #[test]
    fn normalizes_api_deployment() {
        let raw = fixture("raw.yaml");
        let expected = fixture("normalized.yaml");
        assert_eq!(normalize(raw), expected);
    }

    #[test]
    fn status_only_change_is_invisible() {
        let a = fixture("raw.yaml");
        let mut b = a.clone();
        b["status"]["readyReplicas"] = 1.into();
        b["metadata"]["resourceVersion"] = "99999".into();
        b["metadata"]["generation"] = 7.into();
        b["metadata"]["annotations"]["deployment.kubernetes.io/revision"] = "5".into();
        assert_eq!(to_yaml(&normalize(a)).unwrap(), to_yaml(&normalize(b)).unwrap());
    }

    #[test]
    fn spec_change_is_visible() {
        let a = fixture("raw.yaml");
        let mut b = a.clone();
        b["spec"]["replicas"] = 5.into();
        assert_ne!(normalize(a), normalize(b));
    }

    #[test]
    fn idempotent() {
        let n = normalize(fixture("raw.yaml"));
        assert_eq!(normalize(n.clone()), n);
    }
}
