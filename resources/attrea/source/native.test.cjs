const {execFileSync} = require('node:child_process');
const {join} = require('node:path');
const {test} = require('node:test');

test('the standalone Rust portrait matches the artwork and runtime tracks', () => {
    execFileSync(process.execPath, [join(__dirname, 'native.cjs'), '--check']);
});
