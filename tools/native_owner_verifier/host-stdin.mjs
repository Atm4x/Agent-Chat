import { readFileSync } from 'node:fs';
import { createHash } from 'node:crypto';
import { runInNewContext } from 'node:vm';
import { TextDecoder } from 'node:util';

try {
    const [path, digest, pin, ...extra] = process.argv.slice(2);
    if (!path || !/^[0-9a-f]{64}$/i.test(digest ?? '') || !/^[A-Za-z0-9_-]{43}$/.test(pin ?? '') ||
        extra.length || process.stdin.isTTY) throw Error();
    const source = readFileSync(path);
    if (createHash('sha256').update(source).digest('hex') !== digest.toLowerCase()) throw Error();
    const chunks = [];
    let size = 0;
    for await (const chunk of process.stdin) {
        size += chunk.length;
        if (size > 512 * 1024) throw Error();
        chunks.push(chunk);
    }
    const input = JSON.parse(new TextDecoder('utf-8', { fatal: true }).decode(Buffer.concat(chunks)));
    const verifier = runInNewContext(source.toString('utf8') + '\nVerifier', {}, { timeout: 1000 });
    const outcome=verifier.verifyOwnerResult(pin,input,Math.floor(Date.now() / 1000));
    if (outcome !== "verified") {
        console.error('Owner verification failed');
        process.exitCode = outcome === "failed" ? 3 : 1;
    } else {
        console.log(JSON.stringify({origin_verified:true,verifier:'agent-chat-native-owner-verifier/1',
            message_id:input.message_id,revision:input.revision}));
    }
} catch {
    console.error('Owner verification failed');
    process.exitCode = 1;
}
