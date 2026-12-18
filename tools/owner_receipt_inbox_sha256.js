// Hash only the independently retained Worker inbox object, never the proof
// or a payload supplied by the relay. The /3 process verifies all signatures.
// No browser/Node/WebCrypto dependency, to support restricted native V8.
function agentChatInboxPayloadSha256(inbox) {
    const string = x => { if (typeof x !== "string") throw Error("Invalid inbox string"); return x; };
    const number = x => { if (!Number.isSafeInteger(x) || x < 0) throw Error("Invalid inbox number"); return x; };
    if (!Array.isArray(inbox.attachments)) throw Error("Missing inbox attachments");
    const q = inbox.question_answer, i = inbox.image;
    if (q === undefined || i === undefined) throw Error("Missing inbox metadata");
    const payload = {
        text: string(inbox.text), attachments: inbox.attachments.map(string),
        question_answer: q === null ? null : {
            question_id: string(q.question_id), request_id: string(q.request_id),
            question: string(q.question), option_index: q.option_index === null ? null : number(q.option_index),
            answer: string(q.answer)
        },
        image: i === null ? null : {
            name: string(i.name), mime: string(i.mime), width: number(i.width), height: number(i.height),
            size_bytes: number(i.size_bytes), sha256: string(i.sha256),
            ...(i.local_path == null ? {} : {local_path: string(i.local_path)})
        }
    };
    return agentChatSha256Base64Utf8(JSON.stringify(payload));
}

// FIPS 180-4 SHA-256 compression, applied to public expectations and private
// payload bytes kept in this isolate. This does not verify signatures.
function agentChatSha256Base64Utf8(value) {
    const encoded = encodeURIComponent(value);
    const bytes = [];
    for (let n = 0; n < encoded.length; n++) {
        if (encoded[n] === "%") { bytes.push(parseInt(encoded.slice(n + 1, n + 3), 16)); n += 2; }
        else bytes.push(encoded.charCodeAt(n));
        if (bytes.length > 512 * 1024) throw Error("Inbox payload too large");
    }
    const inputLength = bytes.length;
    bytes.push(128);
    while (bytes.length % 64 !== 56) bytes.push(0);
    // Length is bounded below 2^32 bits.
    const bits = inputLength * 8;
    bytes.push(0,0,0,0,bits >>> 24,(bits >>> 16)&255,(bits >>> 8)&255,bits&255);
    const k = [
        0x428a2f98,0x71374491,0xb5c0fbcf,0xe9b5dba5,0x3956c25b,0x59f111f1,0x923f82a4,0xab1c5ed5,
        0xd807aa98,0x12835b01,0x243185be,0x550c7dc3,0x72be5d74,0x80deb1fe,0x9bdc06a7,0xc19bf174,
        0xe49b69c1,0xefbe4786,0x0fc19dc6,0x240ca1cc,0x2de92c6f,0x4a7484aa,0x5cb0a9dc,0x76f988da,
        0x983e5152,0xa831c66d,0xb00327c8,0xbf597fc7,0xc6e00bf3,0xd5a79147,0x06ca6351,0x14292967,
        0x27b70a85,0x2e1b2138,0x4d2c6dfc,0x53380d13,0x650a7354,0x766a0abb,0x81c2c92e,0x92722c85,
        0xa2bfe8a1,0xa81a664b,0xc24b8b70,0xc76c51a3,0xd192e819,0xd6990624,0xf40e3585,0x106aa070,
        0x19a4c116,0x1e376c08,0x2748774c,0x34b0bcb5,0x391c0cb3,0x4ed8aa4a,0x5b9cca4f,0x682e6ff3,
        0x748f82ee,0x78a5636f,0x84c87814,0x8cc70208,0x90befffa,0xa4506ceb,0xbef9a3f7,0xc67178f2
    ];
    const hash = new Int32Array([0x6a09e667,0xbb67ae85,0x3c6ef372,0xa54ff53a,0x510e527f,0x9b05688c,0x1f83d9ab,0x5be0cd19]);
    const w = new Int32Array(64);
    const rot = (x, n) => (x >>> n) | (x << (32 - n));
    for (let start = 0; start < bytes.length; start += 64) {
        for (let j = 0; j < 16; j++) {
            const n = start + j * 4;
            w[j] = (bytes[n] << 24) | (bytes[n+1] << 16) | (bytes[n+2] << 8) | bytes[n+3];
        }
        for (let j = 16; j < 64; j++) {
            const a = w[j-15], b = w[j-2];
            w[j] = w[j-16] + (rot(a,7)^rot(a,18)^(a>>>3)) + w[j-7] + (rot(b,17)^rot(b,19)^(b>>>10));
        }
        let [a,b,c,d,e,f,g,h] = hash;
        for (let j = 0; j < 64; j++) {
            const t1 = (h + (rot(e,6)^rot(e,11)^rot(e,25)) + ((e&f)^(~e&g)) + k[j] + w[j]) | 0;
            const t2 = ((rot(a,2)^rot(a,13)^rot(a,22)) + ((a&b)^(a&c)^(b&c))) | 0;
            h=g; g=f; f=e; e=(d+t1)|0; d=c; c=b; b=a; a=(t1+t2)|0;
        }
        const round = [a,b,c,d,e,f,g,h];
        for (let j = 0; j < 8; j++) hash[j] += round[j];
    }
    const alphabet = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let out = "", acc = 0, pending = 0;
    for (const word of hash) for (let shift = 24; shift >= 0; shift -= 8) {
        acc = (acc << 8) | ((word >>> shift) & 255); pending += 8;
        while (pending >= 6) { pending -= 6; out += alphabet[(acc >>> pending)&63]; }
    }
    if (pending) out += alphabet[(acc << (6 - pending)) & 63];
    return out;
}
