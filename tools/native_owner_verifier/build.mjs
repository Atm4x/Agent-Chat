import { build } from 'esbuild';
import { fileURLToPath } from 'node:url';
const here = path => fileURLToPath(new URL(path, import.meta.url));
await build({
  entryPoints: [here('./entry.mjs')],
  outfile: process.argv[2] ?? here('../../target/native-owner-verifier.js'),
  bundle: true, minify: true, platform: 'browser', format: 'iife', globalName: 'Verifier',
  define: {window:'globalThis', navigator:'{"appName":"Netscape"}'},
});
