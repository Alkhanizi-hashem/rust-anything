// The digest of a tree (or a SyntaxError) that core/tests/acorn.rs computes on the Rust side as well: a canonical
// text of the value (keys sorted, `sourceType` left out, numbers as `String(n)`, strings as \uXXXX escapes except
// printable ASCII, a RegExp as `r`, a BigInt and `null` as `n`), hashed with two FNV-1a 32-bit lanes.
export function canon(v, out = []) {
    if (v === null || v === undefined || typeof v === "bigint") out.push("n");
    else if (typeof v === "boolean") out.push(v ? "t" : "f");
    else if (typeof v === "number") out.push("#" + String(v) + ";");
    else if (typeof v === "string") {
        out.push('"');
        for (let i = 0; i < v.length; i++) {
            const c = v.charCodeAt(i);
            if (c >= 0x20 && c <= 0x7e && c !== 0x22 && c !== 0x5c) out.push(v[i]);
            else out.push("\\u" + c.toString(16).padStart(4, "0"));
        }
        out.push('"');
    } else if (v instanceof RegExp) out.push("r");
    else if (Array.isArray(v)) {
        out.push("[");
        v.forEach((x, i) => { if (i) out.push(","); canon(x, out); });
        out.push("]");
    } else {
        out.push("{");
        let first = true;
        for (const k of Object.keys(v).sort()) {
            if (k === "sourceType" || v[k] === undefined) continue;
            if (!first) out.push(",");
            first = false;
            out.push(k + ":");
            canon(v[k], out);
        }
        out.push("}");
    }
    return out;
}

export function digest(v) {
    const text = canon(v).join("");
    let h1 = 0x811c9dc5, h2 = 0x01000193 ^ 0x9e3779b9;
    for (let i = 0; i < text.length; i++) {
        const c = text.charCodeAt(i);
        h1 = Math.imul(h1 ^ c, 16777619) >>> 0;
        h2 = Math.imul(h2 ^ c, 2246822519) >>> 0;
    }
    return h1.toString(16).padStart(8, "0") + h2.toString(16).padStart(8, "0");
}

export function errorDigest(e) {
    return digest(["E", e.message, e.pos, e.loc.line, e.loc.column, e.raisedAt]);
}
