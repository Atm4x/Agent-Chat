"use strict";
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");
const crypto = require("node:crypto");
const sandbox = vm.createContext({});
vm.runInContext(fs.readFileSync(path.join(__dirname, "../tools/owner_receipt_inbox_sha256.js"), "utf8"), sandbox);
const b64sha = value => crypto.createHash("sha256").update(value, "utf8").digest("base64url");
const vectors = ["", "abc", "\u043f\u0440\u0438\u0432\u0435\u0442 \ud83d\ude42",
    "\u2028\u2029\r\n\0", "a".repeat(512 * 1024)];
for (let n = 0; n < 257; n++) vectors.push("a".repeat(n));
for (const v of vectors) assert.equal(sandbox.agentChatSha256Base64Utf8(v), b64sha(v));
assert.throws(() => sandbox.agentChatSha256Base64Utf8("a".repeat(512 * 1024 + 1)));
const p = {text:"\u0442\u0435\u0441\u0442\r\n", attachments:["C:\\synthetic.txt"], question_answer:null, image:null};
assert.equal(sandbox.agentChatInboxPayloadSha256({...p, owner_receipt_available:true}), b64sha(JSON.stringify(p)));
p.question_answer = {question_id:"q", request_id:"r", question:"\u0427\u0442\u043e?", option_index:0, answer:"a"};
p.image = {name:"synthetic.png", mime:"image/png", width:1, height:2, size_bytes:42, sha256:"synthetic"};
const shuffled = {text:p.text, attachments:p.attachments, image:{...p.image, local_path:null},
    question_answer:{...p.question_answer, unused_field:"ignored as not signed"}};
assert.equal(sandbox.agentChatInboxPayloadSha256(shuffled), b64sha(JSON.stringify(p)));
p.image.local_path = "C:\\synthetic.png";
shuffled.image.local_path = p.image.local_path;
assert.equal(sandbox.agentChatInboxPayloadSha256(shuffled), b64sha(JSON.stringify(p)));
assert.throws(() => sandbox.agentChatInboxPayloadSha256({text:"missing metadata", attachments:[]}));
console.log(vectors.length + " SHA-256 cross-checks and 5 payload/limit checks passed.");
