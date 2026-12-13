// Compare the exact stdout of two response modes for the same edits.
// No model requests. Load js-tiktoken only from the explicit benchmark install.
const { execFileSync } = require("node:child_process");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const modules = process.env.RIFFPAW_TOKENIZER_DIR || path.resolve(__dirname, "../.tools/tokenizer/node_modules");
assert.ok(path.isAbsolute(modules), "Set RIFFPAW_TOKENIZER_DIR to an absolute node_modules path");
const { getEncoding } = require(path.join(modules, "js-tiktoken"));
const encoder = getEncoding("o200k_base");
const bin = path.resolve(__dirname, "../target/release/riffpaw-audio");
const temp = fs.mkdtempSync(path.join(os.tmpdir(), "riffpaw-replies-"));
function run(args, input) {
    const text = execFileSync(bin, args, {cwd: temp, input, encoding: "utf8"});
    const value = JSON.parse(text);
    assert.equal(value.ok, true);
    return { value, tokens: encoder.encode(text).length };
}
try {
    execFileSync("ffmpeg", ["-v", "error", "-nostdin", "-f", "lavfi", "-i",
        "sine=frequency=440:duration=6:sample_rate=48000", "tone.wav"], { cwd: temp });
    const job = JSON.stringify({
        input: "tone.wav", output: "result.wav", keep_ms: [[0,2000],[3000,5000]],
        master: { target_lufs: -16, ceiling_dbtp: -1.5, fade_in_ms: 100, fade_out_ms: 200 }
    });
    for (const action of ["meter", "analyze", "render"]) {
        const args = [action, action === "render" ? "-" : "tone.wav"];
        const full = run(args, job);
        const output = path.join(temp, "result.wav");
        if (action === "render") fs.renameSync(output, path.join(temp, "reference.wav"));
        const brief = run(["--brief", ...args], job);
        if (action === "render") {
            assert.deepEqual(fs.readFileSync(output), fs.readFileSync(path.join(temp, "reference.wav")));
            assert.deepEqual(full.value.master.after, brief.value.loudness);
            assert.equal(full.value.actual.duration_ms, brief.value.duration_ms);
            assert.equal(brief.value.clipped_samples, 0);
            assert.ok(Math.abs(brief.value.loudness.integrated_lufs+16) <= 0.3);
        } else {
            const key = action === "meter" ? "loudness" : "analysis";
            assert.deepEqual(full.value[key], brief.value[key]);
        }
        console.log(JSON.stringify({ action, encoding: "o200k_base",
            full_tokens: full.tokens, brief_tokens: brief.tokens, matched: true }));
    }
} finally {
    fs.rmSync(temp, { recursive: true, force: true });
}
