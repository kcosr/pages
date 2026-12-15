"""Isolated Broker harness used by broker_live.rs. Only local loopback endpoints."""

import contextlib
import http.cookiejar
import json
import os
from pathlib import Path
import secrets
import shutil
import socket
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request
import uuid


def free_origin():
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        return f"http://127.0.0.1:{sock.getsockname()[1]}"


def write_config(root, origin, endpoint, password):
    for name in ("encryption", "hash", "csrf", "pepper"):
        (root / name).write_text(secrets.token_urlsafe(32))
    config = root / "broker.toml"
    config.write_text(f"""
[deployment]
environment = "development"
[identity]
mode = "required"
authority = "managed"
[[identity.sources]]
name = "broker"
type = "broker_tokens"
header = "Authorization"
scheme = "Bearer"
[managed_store]
type = "sqlite"
path = "{root}/managed.sqlite"
auto_migrate = true
[execution_context]
allowed_values = ["internal"]
default_context = "internal"
[credential_encryption]
active_key = "k1"
[[credential_encryption.keys]]
id = "k1"
provider = "file"
path = "{root}/encryption"
[broker_tokens]
hash_key_ref = "file:{root}/hash"
[browser_auth]
enabled = true
public_origin = "{origin}"
csrf_key_ref = "file:{root}/csrf"
[browser_auth.local_password]
enabled = true
pepper_ref = "file:{root}/pepper"
[management]
enabled = true
[management.initial_admin]
mode = "create_if_empty"
principal_id = "admin"
initial_password = "{password}"
[policy]
authority = "managed"
default_decision = "deny"
[imports]
enabled = true
allowed_kinds = ["mcp_http"]
allowed_endpoints = ["{endpoint}"]
[mcp]
enabled = true
public_url = "{origin}/mcp"
[audit]
type = "jsonl"
path = "{root}/audit.jsonl"
[limits]
upload_spool_dir = "{root}/spool"
[limits.invocations]
default = {{ requests = 2000, window = "1m" }}
""")
    return config


class Broker:
    def __init__(self, origin, root, binaries):
        self.origin = origin
        self.root = root
        self.binaries = binaries
        self.api = urllib.request.build_opener(
            urllib.request.ProxyHandler({}),
            urllib.request.HTTPCookieProcessor(http.cookiejar.CookieJar()),
        )
        self.headers = {"Origin": origin, "Content-Type": "application/json"}
        self.env = {"PATH": str(binaries) + os.pathsep + os.defpath, "HOME": str(root),
                    "TMPDIR": str(root), "TOKIO_WORKER_THREADS": "3",
                    "XDG_STATE_HOME": str(root / "state")}

    def send(self, path, payload=None, method="POST"):
        body = json.dumps(payload).encode() if payload is not None else None
        self.headers["X-Agent-Access-Request-Id"] = secrets.token_hex(16)
        req = urllib.request.Request(self.origin + "/v1/" + path, body, self.headers, method=method)
        try:
            with self.api.open(req, timeout=20) as response:
                result = json.load(response)["result"]
        except urllib.error.HTTPError as err:
            reply = json.load(err)
            raise AssertionError((path, err.code, reply.get("reasonCode"), reply.get("reason"))) from None
        if "csrfHeader" in result:
            self.headers[result["csrfHeader"]] = result["csrfToken"]
        return result

    def authenticate(self, password):
        self.send("auth/local/login", {"principalId": "admin", "password": password})
        self.send("auth/local/password/change", {
            "currentPassword": password, "newPassword": secrets.token_urlsafe(24)
        })

    def install(self, endpoint, discovery):
        path = "admin/imports/pages"
        state = self.send("admin/imports", {
            "service": "pages", "displayName": "Pages", "adapterKind": "mcp_http",
            "endpoint": endpoint, "connectionSettings": {},
            "executionBindings": [{"ownerMode": "per_user", "mechanism": "static_token",
                                   "delivery": {"kind": "bearer"}, "status": "configured"}],
            "discovery": {"kind": "slot"}
        })

        def version():
            return {"expectedVersion": state["service"]["version"],
                    "expectedCatalogRevision": state["catalogRevision"]}

        state = self.send(path + "/credentials/discovery", {**version(), "token": discovery}, "PUT")
        state = self.send(path + "/discover", version())
        preview = state["preview"]
        tools = preview["manifest"]["tools"]
        reviewed = json.loads((Path(__file__).parent / "mcp-fixtures/agent-contracts.json").read_text())
        actions = [{"source": {"toolName": op["name"]}, "action": op["name"],
                    "readOnly": not op["write"]} for op in reviewed["operations"]]
        assert len(actions) == len(tools)
        state = self.send(path + "/accept", {
            **version(), "manifestHash": preview["manifestHash"], "selections": actions
        })
        self.send(path + "/status", {**version(), "status": "enabled"})
        self.actions = [t["action"] for t in actions]

    def connect(self, who, personal):
        self.send("admin/principals", {
            "principalId": who, "kind": "user", "role": "user", "selfServiceEnabled": True,
            "agentTokenIssuance": {"mode": "write_capable", "allowedExecutionContexts": ["internal"]}
        })
        self.send("admin/policy/grants", {
            "grantId": "pages-" + who, "service": "pages", "subjects": ["user:" + who],
            "actions": self.actions, "credentialMode": "per_user", "executionContexts": ["internal"],
            "resources": {"resourceIds": [], "resourceGroupIds": []}, "status": "active"
        })
        path = "admin/principals/" + who
        self.set_credential(who, personal)
        issued = self.send(path + "/tokens", {
            "name": "pages-test", "ttl": "8h", "tokenClass": "agent_invoke", "scopes": {
                "readOnly": False, "allowedServices": ["pages"], "allowedExecutionContexts": ["internal"]
            }
        })
        token = self.root / (who + ".token")
        token.write_text(issued["token"])
        config = self.root / (who + ".toml")
        config.write_text(f"""[service]
url = "{self.origin}"
[identity]
header = "Authorization"
scheme = "Bearer"
disabled = false
token_file = "{token}"
""")
        return config

    def set_credential(self, who, token):
        path = "admin/principals/" + who + "/credentials/connections/pages"
        self.send(path, {"profile": "token", "secret": {"token": token}, "metadata": {}}, "PUT")
        self.send(path + "/verify", {})

    def refresh(self):
        path = "admin/imports/pages"
        state = self.send(path, method="GET")
        return self.send(path + "/discover", {
            "expectedVersion": state["service"]["version"],
            "expectedCatalogRevision": state["catalogRevision"]
        })


@contextlib.contextmanager
def launch(binaries, endpoint):
    assert endpoint.startswith("http://127.0.0.1:")
    with tempfile.TemporaryDirectory(prefix="pages-test-") as temp:
        root = Path(temp)
        origin = free_origin()
        password = secrets.token_urlsafe(24)
        config = write_config(root, origin, endpoint, password)
        client = Broker(origin, root, binaries)
        with (root / "logs").open("w") as log:
            server = subprocess.Popen(
                [binaries / "agent-access-broker", "--config", config, "serve",
                 "--listen", origin.removeprefix("http://")],
                stdout=log, stderr=log, cwd=root, env=client.env,
            )
            try:
                for _ in range(200):
                    if server.poll() is not None:
                        raise RuntimeError("Broker startup failed")
                    try:
                        with client.api.open(origin + "/v1/readyz", timeout=1):
                            break
                    except OSError:
                        time.sleep(0.05)
                else:
                    raise TimeoutError("Broker readiness failed")
                client.authenticate(password)
                client.server = server
                yield client
            finally:
                server.terminate()
                try:
                    server.wait(timeout=10)
                except subprocess.TimeoutExpired:
                    server.kill()
                    server.wait()


def rpc_requests(token_id):
    return [
        {"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
            "protocolVersion": "2025-11-25", "clientInfo": {"name": "pages", "version": "1"},
            "capabilities": {}}},
        {"jsonrpc": "2.0", "method": "notifications/initialized"},
        {"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {}},
        {"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {
            "name": "list_projects", "arguments": {"inputs": {}}}},
        {"jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": {
            "name": "check_connection", "arguments": {"inputs": {"token_id": token_id}}}}
    ]


def verify_rpc(replies, projects):
    assert replies[1]["result"]["protocolVersion"] == "2025-11-25"
    tools = {t["name"]: t for t in replies[2]["result"]["tools"]}
    assert tools["list_projects"]["annotations"]["readOnlyHint"]
    assert tools["check_connection"]["annotations"]["readOnlyHint"]
    assert not tools["update_page"]["annotations"]["readOnlyHint"]
    assert "publish" not in tools
    receipt = replies[3]["result"]["structuredContent"]["result"]["upstreamMcp"]["structuredContent"]
    assert receipt == projects
    verified = replies[4]["result"]["structuredContent"]["result"]["upstreamMcp"]["structuredContent"]
    assert verified == {"verified": True, "ingress": "broker"}


def scoped_http(client, token_file, projects, token_id):
    api = urllib.request.build_opener(urllib.request.ProxyHandler({}))
    headers = {"Authorization": "Bearer " + token_file.read_text(),
               "Content-Type": "application/json", "Accept": "application/json, text/event-stream"}
    replies = {}
    for rpc in rpc_requests(token_id):
        request = urllib.request.Request(client.origin + "/mcp/pages", json.dumps(rpc).encode(), headers)
        with api.open(request, timeout=25) as response:
            if rpc["method"] == "initialize":
                headers["Mcp-Session-Id"] = response.headers["mcp-session-id"]
                headers["Mcp-Protocol-Version"] = "2025-11-25"
            if "id" not in rpc:
                assert response.status == 202
                continue
            body = response.read().decode()
            if response.headers.get_content_type() == "text/event-stream":
                data = [line[5:].strip() for line in body.splitlines() if line.startswith("data:")]
                body = next(line for line in reversed(data) if line.startswith("{"))
            replies[rpc["id"]] = json.loads(body)
    verify_rpc(replies, projects)


def scoped_stdio(client, profile, projects, token_id):
    import select
    proc = subprocess.Popen(
        ["agent-access", "--config", profile, "mcp", "serve", "--service", "pages"],
        stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, env=client.env
    )
    replies = {}
    try:
        for request in rpc_requests(token_id):
            proc.stdin.write(json.dumps(request).encode() + b"\n")
            proc.stdin.flush()
            if "id" not in request:
                continue
            assert select.select([proc.stdout], [], [], 20)[0], "stdio response timed out"
            replies[request["id"]] = json.loads(proc.stdout.readline())
        verify_rpc(replies, projects)
    finally:
        proc.stdin.close()
        try:
            proc.wait(timeout=5)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.wait()


def pages(client, profile, binary, *args, succeeds=True, timeout=90, expected_code=None):
    result = subprocess.run(
        [binary, *args, "--json", "--via", "broker", "--broker-config", profile],
        env=client.env, cwd=client.root, capture_output=True, timeout=timeout, check=False,
    )
    if not succeeds:
        assert result.returncode, "Expected managed call to be refused"
        if expected_code is not None:
            assert result.returncode == expected_code, (args[0], result.returncode)
        return None
    if result.returncode:
        error = json.loads(result.stderr.splitlines()[-1])
        raise AssertionError((args[0], error["error"]["code"]))
    assert b"Broker request " in result.stderr
    return json.loads(result.stdout)


def measure(client, profile, binary, project_id):
    """Use the same executable, import, grant and personal token for three package sizes."""
    def publish(path, title):
        size = sum(f.stat().st_size for f in path.rglob("*") if f.is_file()) if path.is_dir() else path.stat().st_size
        start = time.monotonic()
        result = pages(client, profile, binary, "publish", path, "--name", title,
                       "--project", project_id, timeout=900)
        elapsed = time.monotonic() - start
        assert result["status"] == "published"
        manifest = pages(client, profile, binary, "files", "--page", result["page_id"], "--revision", "1")
        assert sum(f["size"] for f in manifest["files"]) == size
        assert result["manifest_hash"] == manifest["manifest_hash"]
        chunks = 0 if size <= 49152 else (size + 49151) // 49152
        print(f"{title}: {size} bytes, {chunks} chunks, {elapsed:.2f}s", file=sys.stderr, flush=True)

    small = client.root / "sample.html"
    small.write_text("<h1>Hello</h1>")
    publish(small, "Single HTML")
    guide = client.root / "guide"
    shutil.copytree(Path(__file__).parent / "fixtures/field-guide", guide)
    with (guide / "index.html").open("a") as index:
        for i in range(12):
            shutil.copyfile(guide / "sky.svg", guide / f"frame-{i}.svg")
            index.write(f'<img src="frame-{i}.svg" alt="Frame {i}">')
    publish(guide, "Multi-image guide")
    remaining = 25 * 1024 * 1024 - 1 - sum(f.stat().st_size for f in guide.rglob("*") if f.is_file())
    for i in range(3):
        n = min(9 * 1024 * 1024, remaining)
        (guide / f"data-{i}.txt").write_bytes(bytes([65 + i]) * n)
        remaining -= n
    assert remaining == 0
    publish(guide, "Near package limit")


def exercise(binaries, binary, fixture):
    endpoint = fixture["endpoint"]
    with launch(binaries, endpoint) as client:
        client.install(endpoint, fixture["discovery"])
        first = client.connect("ada", fixture["first"])
        second = client.connect("sam", fixture["second"])
        projects = pages(client, first, binary, "projects")
        assert [p["id"] for p in projects["items"]] == [fixture["project_id"]]
        other = pages(client, second, binary, "projects")
        assert [p["id"] for p in other["items"]] == [fixture["second_project_id"]]
        scoped_http(client, first.with_suffix(".token"), projects, fixture["first_id"])
        scoped_stdio(client, first, projects, fixture["first_id"])
        if os.environ.get("PAGES_TEST_BROKER_BENCH") == "1":
            measure(client, first, binary, fixture["project_id"])
        content = client.root / "report"
        content.mkdir()
        (content / "index.html").write_text("<h1>Andromedafield</h1>")
        (content / "chart.svg").write_text("<svg>" + " " * 180000 + "</svg>")
        created = pages(client, first, binary, "publish", content, "--name", "Broker report")
        assert created["status"] == "published" and created["published_revision"] == 1
        page = created["page_id"]
        pages(client, second, binary, "get", "--page", page, succeeds=False)

        (content / "index.html").write_text("<h1>Novaspectrum</h1>")
        args = ["publish", content, "--page", page, "--expected-revision", "1",
                "--operation-id", str(uuid.uuid4())]
        update = pages(client, first, binary, *args)
        assert update["status"] == "pending" and update["live_revision"] == 1
        receipt = pages(client, first, binary, "receipt", "--operation", update["operation_id"])
        assert receipt == update
        assert pages(client, first, binary, "status", "--submission", receipt["submission_id"])["status"] == "pending"
        pages(client, second, binary, "status", "--submission", receipt["submission_id"], succeeds=False)
        pages(client, second, binary, "receipt", "--operation", update["operation_id"], succeeds=False)

        def hits(profile, term, include=False):
            options = ["--include-text"] if include else []
            rows = pages(client, profile, binary, "search", term, *options)
            return [item["id"] for item in rows["items"]]

        assert hits(first, "Andromedafield", True) == [page]
        assert not hits(first, "Novaspectrum", True)
        assert not hits(second, "Andromedafield", True)
        assert not hits(second, "Broker report")
        print(json.dumps({"page_id": page, "submission_id": update["submission_id"]}), flush=True)
        assert sys.stdin.readline() == "ready\n"
        final = pages(client, first, binary, "status", "--submission", receipt["submission_id"])
        assert final["status"] == "published" and final["published_revision"] == 2
        assert not hits(first, "Andromedafield", True)
        assert hits(first, "Novaspectrum", True) == [page]
        assert hits(second, "Broker report") == [page]
        assert hits(second, "Novaspectrum", True) == [page]
        assert not hits(second, "Novaspectrum")
        print("remove", flush=True)
        assert sys.stdin.readline() == "ready\n"
        assert not hits(second, "Broker report")
        assert not hits(second, "Novaspectrum", True)
        pages(client, second, binary, "get", "--page", page, succeeds=False)
        def check_connection(profile, key, **kwargs):
            answer = pages(client, profile, binary, "check-connection", "--token-id", fixture[key], **kwargs)
            if kwargs.get("succeeds", True):
                assert answer == {"verified": True, "ingress": "broker"}

        # Both credentials still work. Prove the broker switched the exact
        # personal binding before allowing revocation of the original.
        check_connection(first, "first_id")
        check_connection(first, "replacement_id", succeeds=False, expected_code=3)
        check_connection(second, "first_id", succeeds=False, expected_code=3)
        client.set_credential("ada", fixture["replacement"])
        check_connection(first, "replacement_id")
        check_connection(first, "first_id", succeeds=False, expected_code=3)

        # An upstream submit-only token can verify its own route, without
        # receiving Browse. Simulate a stale binding after revocation.
        client.set_credential("sam", fixture["limited"])
        check_connection(second, "limited_id")
        pages(client, second, binary, "projects", succeeds=False)
        print("rotate", flush=True)
        assert sys.stdin.readline() == "ready\n"
        check_connection(second, "limited_id", succeeds=False)
        client.set_credential("sam", fixture["second"])
        check_connection(first, "replacement_id")
        recovered = pages(client, first, binary, "receipt", "--operation", update["operation_id"])
        assert recovered == update
        assert pages(client, first, binary, *args) == update
        pages(client, first, binary, *args, "--message", "Repurposed operation", succeeds=False, expected_code=4)
        print("upgrade", flush=True)
        assert sys.stdin.readline() == "ready\n"
        refreshed = client.refresh()
        assert "quarantined" in json.dumps(refreshed["service"])
        pages(client, first, binary, "projects", succeeds=False)
        list_args = ["list", "--project", fixture["project_id"]]
        assert pages(client, first, binary, *list_args)["items"]
        client.send("admin/policy/grants/pages-ada/disable", {"expectedVersion": 1})
        pages(client, first, binary, *list_args, succeeds=False)
        check_connection(first, "replacement_id", succeeds=False)
        other_args = ["list", "--project", fixture["second_project_id"]]
        pages(client, second, binary, *other_args)
        check_connection(second, "second_id")
        client.send("admin/principals/sam/credentials/connections/pages", method="DELETE")
        pages(client, second, binary, *other_args, succeeds=False)
        check_connection(second, "second_id", succeeds=False)
        client.server.terminate()
        client.server.wait(timeout=10)
        pages(client, first, binary, "projects", succeeds=False)
        assert not any(client.root.glob(".tmp*"))
        print(json.dumps({"page_id": page, "submission_id": update["submission_id"]}))


if __name__ == "__main__":
    os.umask(0o077)
    exercise(Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve(), json.loads(sys.stdin.readline()))
