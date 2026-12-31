import { readFileSync, writeFileSync } from 'node:fs';

const manifest = 'crates/batteryshow-windows/Cargo.toml';
const config = 'crates/batteryshow-windows/tauri.conf.json';
const read = file => readFileSync(file, 'utf8');
const cargo = read(manifest);
const current = cargo.match(/^version = "([^"]+)"\s*$/m)?.[1];
const [mode, requested] = process.argv.slice(2);
const version = mode === '--set' ? requested : current;
const valid = /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/;
if (!valid.test(current) || !valid.test(version) || !['--set','--check'].includes(mode)) {
  throw Error('Expected --check [vX.Y.Z] or --set X.Y.Z');
}
if (mode === '--check' && requested && requested !== 'v' + current) {
  throw Error('Expected tag v' + current);
}
if (mode === '--set' && version.localeCompare(current, 'en', { numeric: true }) <= 0) {
  throw Error('Version must be newer than ' + current);
}

// Edit only the application entries. Preserve dependency versions and formatting.
const files = [
  [manifest, /^(version = ")([^"]+)"/m],
  ['Cargo.lock', /^(name = "batteryshow-windows"\r?\nversion = ")([^"]+)"/m],
  [config, /^(  "version": ")([^"]+)"/m],
  ['frontend/package.json', /^(  "version": ")([^"]+)"/m],
  ['frontend/package-lock.json', /^(  "version": ")([^"]+)"/m,
    /^(    "": \{\r?\n      "name": "batteryshow-ui",\r?\n      "version": ")([^"]+)"/m],
];
const changes = files.map(([file, ...patterns]) => {
  let content = read(file);
  for (const pattern of patterns) {
    if (content.match(pattern)?.[2] !== current) throw Error(file + ' must match ' + current);
    content = content.replace(pattern, (_, prefix) => prefix + version + '"');
  }
  return [file, content];
});
if (mode === '--set') {
  for (const [file, content] of changes) writeFileSync(file, content);
}
console.log('BatteryShow ' + version);
