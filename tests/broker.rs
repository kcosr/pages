//! Deterministic client fault injection. The separate broker_live test exercises
//! real imports and invocations through both executables and PostgreSQL.
#![cfg(unix)]
use serde_json::{Value, json};
use std::{fs, os::unix::fs::PermissionsExt, process::Command};
use tempfile::TempDir;
use uuid::Uuid;

const ADAPTER: &str = r#"#!/usr/bin/env python3
import json, os, stat, sys
from pathlib import Path
assert sys.argv[1:4] == ["--config","personal config.toml","invoke"]
assert sys.argv[5] == "--input-file" and len(sys.argv) == 7
assert not any(k.startswith("PAGES_") or k.startswith("DATABASE_URL") for k in os.environ)
path = Path(sys.argv[6])
assert stat.S_IMODE(path.stat().st_mode) == 0o600 and path.parent == Path(os.environ["TMPDIR"])
data = json.loads(path.read_bytes())
mode = os.environ["SCENARIO"]
service, action = sys.argv[4].split(".")
assert service == "guides"
with Path("calls").open("a") as f:
    f.write(action + "\n")
print("sensitive-subprocess-debug", file=sys.stderr)
def reply(code, result, **extra):
    print(json.dumps(dict(action=action, service=service, brokerRequestId="probe_42", result=result, **extra)))
    sys.exit(code)
def deliver(value,failed=False):
    reply(1 if failed else 0,{"upstreamMcp":{"structuredContent":value,"isError":failed}},
        decision="error" if failed else "allow")
if mode=="denied":
    reply(2, {}, decision="deny")
if mode=="invalid":
    print("malformed upstream")
    sys.exit(0)
if action=="check_connection":
    assert data=={"token_id":"8b546a13-48b1-41a7-b4d1-6167cb15466a"}
    if mode=="reflected":
        deliver({"verified":True, "ingress":"broker", **data})
    deliver({"verified":mode!="unverified","ingress":"direct" if mode=="mismatch" else "broker"})
if action=="roots":
    if mode=="limited" and Path("calls").read_text().count("roots")==1:
        reply(7, {"retryAfterSeconds":1},reasonCode="rate_limited")
    deliver({"items":[],"next_cursor":None})
if action=="offer":
    assert data["files"][0]["text"] == "<h1>Secret report</h1>"
    Path("operation").write_text(data["operation_id"])
    if mode.startswith("reject/"):
        _, status, error = mode.split("/")
        reply(1,{"mutationStatus":"unknown","toolDispatched":True,"retrySafe":False,
                "upstreamMcp":{"isError":True,"structuredContent":{"error":{"code":error,"status":int(status),"message":"Request rejected."}}}})
    reply(7,{"mutationStatus":"unknown","toolDispatched":True,"retrySafe":False},reasonCode="rate_limited")
assert action=="find" and data["operation_id"]==Path("operation").read_text()
if mode=="uncertain":
    deliver({"error":{"code":"not_found","status":404,"message":"Unknown operation."}},True)
deliver(dict(operation_id=data["operation_id"],manifest_hash=os.environ["TEST_MANIFEST"],
    page_id="fed3309a-43d2-44f2-81f3-6a0ea411a7cc",submission_id="ac09519c-8dbd-44c1-bc68-75530032f473",
    status="pending", review_url="https://pages.example.org/review/demo",viewer_url=None,
    published_revision=None,live_revision=None,review_reason="policy",base_revision=None,warnings=[]))
"#;

struct Harness(TempDir);
impl Harness {
    fn new() -> Self {
        let home = tempfile::tempdir().unwrap();
        let path = home.path();
        fs::create_dir(path.join("tmp")).unwrap();
        fs::write(path.join("agent-access"), ADAPTER).unwrap();
        fs::set_permissions(path.join("agent-access"), fs::Permissions::from_mode(0o700)).unwrap();
        fs::write(
            path.join("client.toml"),
            r#"
via="broker"
project="8b546a13-48b1-41a7-b4d1-6167cb15466a"
[broker]
service="guides"
config="personal config.toml"
[broker.actions]
list_projects="roots"
create_page="offer"
get_operation="find"
"#,
        )
        .unwrap();
        fs::write(path.join("report.html"), "<h1>Secret report</h1>").unwrap();
        Self(home)
    }
    fn call(&self, mode: &str, args: &[&str], exit: i32) -> Value {
        let root = self.0.path();
        let payload = fs::read(root.join("report.html")).unwrap();
        let hash =
            pages::publishing::manifest_hash(&json!([{"path":"index.html","size":payload.len(),
                 "sha256":hex::encode(pages::digest(&payload))}]))
            .unwrap();
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_pages"));
        cmd.env_clear()
            .current_dir(root)
            .env("PATH", format!("{}:/usr/bin:/bin", root.display()))
            .env("SCENARIO", mode)
            .env("TEST_MANIFEST", hash)
            .env("XDG_STATE_HOME", root)
            .env("TMPDIR", root.join("tmp"))
            .env("TOKIO_WORKER_THREADS", "2")
            .env("PAGES_PROFILE", "client.toml")
            .env("PAGES_TOKEN", "sensitive-pages-secret")
            .env("PAGES_OWNER_DATABASE_URL", "sensitive-pages-secret")
            .env("DATABASE_URL", "sensitive-pages-secret")
            .args(args)
            .arg("--json");
        let output = cmd.output().unwrap();
        let err = String::from_utf8(output.stderr).unwrap();
        let out = String::from_utf8(output.stdout).unwrap();
        for value in ["sensitive-", "Secret report"] {
            assert!(!err.contains(value) && !out.contains(value));
        }
        assert_eq!(output.status.code(), Some(exit), "{mode}: {err}");
        assert_eq!(fs::read_dir(root.join("tmp")).unwrap().count(), 0);
        if exit == 0 {
            assert!(err.contains("Broker request probe_42"));
            serde_json::from_str(&out).unwrap()
        } else {
            assert!(out.is_empty());
            serde_json::from_str(err.lines().last().unwrap()).unwrap()
        }
    }
    fn calls(&self) -> String {
        fs::read_to_string(self.0.path().join("calls")).unwrap()
    }
}

const SUBMIT: &[&str] = &["publish", "report.html", "--name", "Observation atlas"];
#[test]
fn proof_requires_the_selected_ingress_and_a_positive_closed_response() {
    let args = [
        "check-connection",
        "--via",
        "broker",
        "--token-id",
        "8b546a13-48b1-41a7-b4d1-6167cb15466a",
    ];
    let harness = Harness::new();
    assert_eq!(
        harness.call("ok", &args, 0),
        json!({"verified":true,"ingress":"broker"})
    );
    for mode in ["mismatch", "unverified", "reflected"] {
        let error = harness.call(mode, &args, 5);
        assert_eq!(error["error"]["code"], "unavailable");
        assert!(!error.to_string().contains(args[4]));
    }
    assert_eq!(harness.calls(), "check_connection\n".repeat(4));
}

#[test]
fn uncertain_dispatch_uses_one_receipt_lookup_without_replaying_the_write() {
    let harness = Harness::new();
    let receipt = harness.call("recover", SUBMIT, 0);
    assert_eq!(receipt["status"], "pending");
    assert!(receipt["published_revision"].is_null());
    assert_eq!(harness.calls(), "offer\nfind\n");
    assert_eq!(
        fs::read_dir(harness.0.path().join("pages/pending"))
            .unwrap()
            .count(),
        0
    );
}

#[test]
fn unresolved_write_retains_only_an_id_and_digest_and_rejects_changed_local_input() {
    let harness = Harness::new();
    let err = harness.call("uncertain", SUBMIT, 6);
    assert_eq!(err["error"]["code"], "uncertain_outcome");
    let root = harness.0.path();
    let key = fs::read_to_string(root.join("operation")).unwrap();
    Uuid::parse_str(&key).unwrap();
    let pending = root.join(format!("pages/pending/{key}.json"));
    assert_eq!(
        fs::metadata(&pending).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let journal: Value = serde_json::from_slice(&fs::read(&pending).unwrap()).unwrap();
    assert_eq!(journal.as_object().unwrap().len(), 2);
    assert_eq!(journal["operation_id"], key);
    assert_eq!(journal["digest"].as_str().unwrap().len(), 64);
    let changed = harness.call(
        "uncertain",
        &[
            "publish",
            "report.html",
            "--name",
            "Changed",
            "--operation-id",
            &key,
        ],
        4,
    );
    assert_eq!(changed["error"]["code"], "operation_mismatch");
    assert_eq!(harness.calls(), "offer\nfind\n");
}

#[test]
fn no_direct_fallback_or_silent_success_for_denial_and_malformed_results() {
    let harness = Harness::new();
    assert_eq!(
        harness.call("denied", &["projects"], 3)["error"]["code"],
        "broker_denied"
    );
    assert_eq!(
        harness.call("invalid", &["projects"], 5)["error"]["code"],
        "unavailable"
    );
    assert_eq!(
        harness.call("reject/409/operation_mismatch", SUBMIT, 4)["error"]["code"],
        "operation_mismatch"
    );
    assert_eq!(harness.calls(), "roots\nroots\noffer\n");
}

#[test]
fn pages_conflicts_quotas_and_size_errors_preserve_direct_cli_semantics() {
    let harness = Harness::new();
    for (status, code, exit) in [
        (409, "package_withdrawn", 4),
        (409, "upload_incomplete", 4),
        (409, "upload_unsealed", 4),
        (409, "already_exists", 4),
        (409, "reference_changed", 4),
        (429, "upload_quota", 5),
        (429, "submission_rate", 5),
        (429, "project_quota", 5),
        (413, "package_too_large", 2),
        (403, "microsoft_sign_in_required", 3),
    ] {
        let error = harness.call(&format!("reject/{status}/{code}"), SUBMIT, exit);
        assert_eq!(error["error"]["code"], code);
        assert_eq!(error["error"]["retryable"], status == 429);
    }
    assert_eq!(harness.calls(), "offer\n".repeat(10));
}

#[test]
fn only_admission_rate_limits_allow_automatic_retry() {
    let harness = Harness::new();
    assert_eq!(
        harness.call("limited", &["projects"], 0)["items"],
        json!([])
    );
    assert_eq!(harness.calls(), "roots\nroots\n");
}
