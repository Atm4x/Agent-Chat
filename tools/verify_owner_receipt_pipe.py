"""Independent, one-shot Windows Agent Chat receipt verification bridge."""
import argparse
import ctypes as w
from ctypes import wintypes as t
import hashlib
import json
import os
import pathlib
import queue
import re
import secrets
import subprocess
import threading
import time

LIMIT = 512 * 1024
ROUTE = ("device_id", "app_instance_id", "run_id", "chat_id",
         "assignment_id", "recipient_role")
INVALID = w.c_void_p(-1).value


def exact(obj, names):
    if not isinstance(obj, dict) or set(obj) != set(names):
        raise ValueError()


def decode(raw):
    def pairs(items):
        result = dict(items)
        if len(result) != len(items):
            raise ValueError()
        return result

    def reject_constant(_):
        raise ValueError()

    return json.loads(raw.decode("utf-8"), object_pairs_hook=pairs,
                      parse_constant=reject_constant)


def check(inp, expected, digest):
    exact(inp, ("route", "message_id", "revision", "replay_after", "payload", "proof"))
    for key in ("message_id", "revision", "replay_after", "route"):
        if inp[key] != expected[key]:
            raise ValueError()
    for obj in (inp, inp["replay_after"]):
        if any(type(obj[key]) is not int for key in ("message_id", "revision")):
            raise ValueError()
    exact(inp["payload"], ("text", "attachments", "question_answer", "image"))
    proof = inp["proof"]
    exact(proof, ("verification", "current_owner_message", "delegation", "receipt"))
    if proof["current_owner_message"] is not True or proof["verification"] != "signed":
        raise ValueError()
    body = proof["receipt"]["body"]
    if body["message_sha256"] != digest:
        raise ValueError()
    # The unmodified verifier independently hashes the canonical payload and
    # verifies both signatures, exact route, revision, replay and expiry.


def api(lib, name, args, restype):
    fn = getattr(lib, name)
    fn.argtypes = args
    fn.restype = restype
    return fn


def receive(name, results):
    class SA(w.Structure):
        _fields_ = [("length", t.DWORD), ("descriptor", w.c_void_p), ("inherit", t.BOOL)]

    k = w.WinDLL("kernel32", use_last_error=True)
    a = w.WinDLL("advapi32", use_last_error=True)
    close = api(k, "CloseHandle", [t.HANDLE], t.BOOL)
    free = api(k, "LocalFree", [w.c_void_p], w.c_void_p)
    create = api(k, "CreateNamedPipeW", [t.LPCWSTR] + [t.DWORD]*6 + [w.POINTER(SA)], t.HANDLE)
    connect = api(k, "ConnectNamedPipe", [t.HANDLE, w.c_void_p], t.BOOL)
    read = api(k, "ReadFile", [t.HANDLE, w.c_void_p, t.DWORD, w.POINTER(t.DWORD), w.c_void_p], t.BOOL)
    convert = api(a, "ConvertStringSecurityDescriptorToSecurityDescriptorW",
                  [t.LPCWSTR, t.DWORD, w.POINTER(w.c_void_p), w.c_void_p], t.BOOL)
    token = t.HANDLE()
    open_token = api(a, "OpenProcessToken", [t.HANDLE, t.DWORD, w.POINTER(t.HANDLE)], t.BOOL)
    proc = api(k, "GetCurrentProcess", [], t.HANDLE)
    get_info = api(a, "GetTokenInformation",
                   [t.HANDLE, t.DWORD, w.c_void_p, t.DWORD, w.POINTER(t.DWORD)], t.BOOL)
    sid_string = api(a, "ConvertSidToStringSidW", [w.c_void_p, w.POINTER(w.c_void_p)], t.BOOL)
    handle = None
    try:
        if not open_token(proc(), 8, w.byref(token)):
            raise OSError()
        try:
            n = t.DWORD()
            get_info(token, 1, None, 0, w.byref(n))
            buf = w.create_string_buffer(n.value)
            if not get_info(token, 1, buf, n.value, w.byref(n)):
                raise OSError()
            sid = w.c_void_p()
            if not sid_string(w.cast(buf, w.POINTER(w.c_void_p))[0], w.byref(sid)):
                raise OSError()
            try:
                own_sid = w.wstring_at(sid)
            finally:
                free(sid)
        finally:
            close(token)
        descriptor = w.c_void_p()
        if not convert(f"D:P(A;;GRGW;;;{own_sid})", 1, w.byref(descriptor), None):
            raise OSError()
        try:
            attrs = SA(w.sizeof(SA), descriptor, False)
            # Inbound, first instance, byte stream, reject remote, max one client.
            handle = create(name, 0x00080001, 8, 1, 0, 8192, 0, w.byref(attrs))
        finally:
            free(descriptor)
        if handle == INVALID or handle is None:
            raise OSError()
        results.put(("ready", None))
        if not connect(handle, None) and w.get_last_error() != 535:
            raise OSError()
        data = bytearray()
        block = w.create_string_buffer(8192)
        n = t.DWORD()
        while True:
            if not read(handle, block, len(block), w.byref(n), None):
                if w.get_last_error() in (109, 232):
                    break
                raise OSError()
            if not n.value:
                break
            if len(data) + n.value > LIMIT:
                raise ValueError()
            data.extend(block.raw[:n.value])
        results.put(("receipt", bytes(data)))
    except Exception:
        results.put(("failure", None))
    finally:
        if handle not in (INVALID, None):
            close(handle)


def verify_binary(path, pinned_hash, pin, raw, timeout):
    import msvcrt

    k = w.WinDLL("kernel32", use_last_error=True)
    create_file = api(k, "CreateFileW", [t.LPCWSTR, t.DWORD, t.DWORD, w.c_void_p,
                                        t.DWORD, t.DWORD, t.HANDLE], t.HANDLE)
    close = api(k, "CloseHandle", [t.HANDLE], t.BOOL)
    # Hold a read-only sharing lock across hashing and execution.
    handle = create_file(str(path), 0x80000000, 1, None, 3, 0, None)
    if handle in (INVALID, None):
        raise OSError()
    try:
        fd = msvcrt.open_osfhandle(handle, os.O_RDONLY | os.O_BINARY)
    except Exception:
        close(handle)
        raise
    with os.fdopen(fd, "rb") as binary:
        if not secrets.compare_digest(hashlib.file_digest(binary, "sha256").hexdigest(), pinned_hash):
            raise ValueError()
        result = subprocess.run([str(path), "verify-owner", pin], input=raw,
                                stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                                timeout=timeout, check=True, creationflags=subprocess.CREATE_NO_WINDOW)
    return decode(result.stdout)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in (*ROUTE, "verifier", "verifier_sha256", "fingerprint", "payload_sha256"):
        parser.add_argument("--" + name.replace("_", "-"), required=True)
    for name in ("message_id", "revision", "after_message_id", "after_revision"):
        parser.add_argument("--" + name.replace("_", "-"), required=True, type=int)
    args = parser.parse_args()
    if (os.name != "nt" or args.recipient_role != "worker" or
        not re.fullmatch(r"[a-f0-9]{64}", args.verifier_sha256) or
        not re.fullmatch(r"[A-Za-z0-9_-]{42}[AEIMQUYcgkosw048]", args.payload_sha256) or
        not re.fullmatch(r"[A-Za-z0-9_-]{42}[AEIMQUYcgkosw048]", args.fingerprint) or
        not 0 <= args.after_message_id < args.message_id or
        not 0 <= args.after_revision < args.revision):
        raise ValueError()
    path = pathlib.Path(args.verifier).resolve(strict=True)
    if not path.drive or path.drive.startswith("\\\\") or path.suffix.lower() != ".exe":
        raise ValueError()
    expected = {"route": {k: getattr(args, k) for k in ROUTE},
                "message_id": args.message_id, "revision": args.revision,
                "replay_after": {"message_id": args.after_message_id,
                                 "revision": args.after_revision}}
    nonce = secrets.token_hex(16)
    results = queue.Queue()
    deadline = time.monotonic() + 30
    threading.Thread(target=receive, args=(r"\\.\pipe\agentchat-owner-verify-" + nonce, results),
                     daemon=True).start()
    if results.get(timeout=5)[0] != "ready":
        raise OSError()
    print(json.dumps({"nonce": nonce}), flush=True)
    tag, raw = results.get(timeout=max(0.01, deadline - time.monotonic()))
    if tag != "receipt":
        raise OSError()
    check(decode(raw), expected, args.payload_sha256)
    verdict = verify_binary(path, args.verifier_sha256, args.fingerprint, raw,
                            max(0.01, deadline - time.monotonic()))
    scope = verdict["scope"]
    if (verdict["origin_verified"] is not True or
        verdict["verifier"] not in ("agent-chat-managed-owner-verifier/2", "agent-chat-managed-owner-verifier/3") or
        verdict["message_id"] != args.message_id or verdict["revision"] != args.revision or
        any(scope[k] != expected["route"][k]
            for k in ("run_id", "chat_id", "assignment_id", "recipient_role"))):
        raise ValueError()


if __name__ == "__main__":
    try:
        main()
    except Exception:
        print('{"origin_verified":false}', flush=True)
        raise SystemExit(1)
    print('{"origin_verified":true}', flush=True)
