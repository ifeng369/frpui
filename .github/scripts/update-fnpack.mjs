import { createHash } from 'node:crypto';
import { readFileSync, statSync, writeFileSync } from 'node:fs';

const [version, tag, repo, fpkPath, notesPath] = process.argv.slice(2);
if (!version || !tag || !repo || !fpkPath) {
  console.error('usage: update-fnpack.mjs <version> <tag> <repo> <fpk> [notes]');
  process.exit(1);
}

const manifestPath = 'fnpack.json';
const manifest = JSON.parse(readFileSync(manifestPath, 'utf8'));
const app = manifest.apps?.frpui;
if (!app) {
  throw new Error('fnpack.json missing apps.frpui');
}

const fpk = readFileSync(fpkPath);
const sha256 = createHash('sha256').update(fpk).digest('hex');
const size = statSync(fpkPath).size;
const notes = notesPath
  ? readFileSync(notesPath, 'utf8').trim()
  : `FrpUI ${tag}`;

app.releases = {
  [version]: {
    updated_at: new Date().toISOString(),
    changelog: notes,
    packages: {
      x86: {
        download_url: `https://github.com/${repo}/releases/download/${tag}/FrpUI-nas-${version}-amd64.fpk`,
        sha256,
        size
      }
    }
  }
};

writeFileSync(manifestPath, `${JSON.stringify(manifest, null, 2)}\n`, 'utf8');
console.log(`updated fnpack.json -> ${version} (${size} bytes, ${sha256})`);
