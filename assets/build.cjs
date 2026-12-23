// This file is an IIFE body; the caller supplies the DevKit environment.
const rbFs = require('node:fs');
const rbPath = require('node:path');
const rbSpawn = require('node:child_process').spawn;

async function runBuild({ kind, profile, jobs, source, build, log, artifacts = [], targetFlags = {cmake:[], cargo:[]} }) {
  if (!['cmake', 'cargo', 'ninja'].includes(kind)) throw new Error(`Unknown build kind: ${kind}`);
  if (!['Debug', 'Release'].includes(profile)) throw new Error('profile must be Debug or Release');
  if (!Number.isInteger(jobs) || jobs < 1 || jobs > 128) throw new Error('jobs must be 1..128');
  if (typeof log !== 'function') throw new Error('log must be a function');
  if (![source, build].every(p => typeof p === 'string' && rbPath.isAbsolute(p))) throw new Error('source and build must be absolute directories');
  source = rbFs.realpathSync(source);
  build = rbFs.realpathSync(build);
  if (![source, build].every(p => rbFs.statSync(p).isDirectory())) throw new Error('source and build must be directories');
  const beneath = (root, p) => { const r = rbPath.relative(root, p); return r !== '' && r !== '..' && !r.startsWith('..' + rbPath.sep) && !rbPath.isAbsolute(r); };
  if (source === build || beneath(source, build) || beneath(build, source)) throw new Error('source and build must not overlap');
  if (!Array.isArray(artifacts) || !artifacts.every(p => typeof p === 'string' && p.length && !rbPath.isAbsolute(p))) throw new Error('artifacts must contain relative paths');
  const inside = p => {
    const a = rbPath.resolve(build, p);
    if (!beneath(build, a)) throw new Error(`Path is outside build directory: ${p}`);
    return a;
  };
  artifacts.forEach(inside);
  const checkArtifact = p => {
    const a = inside(p);
    if (!rbFs.existsSync(a)) throw new Error(`Artifact does not exist: ${a}`);
    if (!beneath(build, rbFs.realpathSync(a))) throw new Error(`Artifact link escapes build directory: ${a}`);
    const visited = new Set();
    const check = q => {
      const real = rbFs.realpathSync(q);
      if (!beneath(build, real)) throw new Error(`Artifact member escapes build directory: ${q}`);
      if (visited.has(real)) return;
      visited.add(real);
      if (rbFs.statSync(q).isDirectory()) for (const name of rbFs.readdirSync(q)) check(rbPath.join(q, name));
    };
    check(a);
    return a;
  };
  const run = (exe, args, { cwd = source, capture = false, onLine } = {}) => new Promise((resolve, reject) => {
    log(`$ ${exe} ${args.map(a => JSON.stringify(a)).join(' ')}\n`);
    const child = rbSpawn(exe, args, { cwd, env: process.env, stdio: ['ignore', 'pipe', 'pipe'], windowsHide: true });
    let out = '', pending = '';
    let callbackError;
    child.stdout.setEncoding('utf8'); child.stderr.setEncoding('utf8');
    child.stdout.on('data', chunk => {
      if (capture) out += chunk;
      if (onLine) {
        pending += chunk;
        let n;
        while ((n = pending.indexOf('\n')) !== -1) {
          const line = pending.slice(0, n).replace(/\r$/, ''); pending = pending.slice(n + 1);
          try { onLine(line); } catch (e) { callbackError = e; child.kill(); break; }
        }
      } else if (!capture) log(chunk);
    });
    child.stderr.on('data', chunk => log(chunk));
    child.on('error', reject);
    child.on('close', (code, signal) => {
      if (onLine && pending && !callbackError) { try { onLine(pending); } catch (e) { callbackError = e; } }
      if (callbackError) reject(callbackError);
      else if (code !== 0) reject(new Error(`${exe} failed (exit=${code}, signal=${signal || 'none'})`));
      else resolve(out);
    });
  });
  let found = [];
  if (kind === 'cmake') {
    const query = rbPath.join(build, '.cmake', 'api', 'v1', 'query');
    rbFs.mkdirSync(query, { recursive: true });
    rbFs.writeFileSync(rbPath.join(query, 'codemodel-v2'), '');
    await run('cmake', ['-S', source, '-B', build, '-G', 'Ninja', `-DCMAKE_BUILD_TYPE=${profile}`, '-DCMAKE_EXPORT_COMPILE_COMMANDS=ON', ...targetFlags.cmake]);
    await run('cmake', ['--build', build, '--parallel', String(jobs)]);
    if (!artifacts.length) {
      const reply = rbPath.join(build, '.cmake', 'api', 'v1', 'reply');
      const index = rbFs.readdirSync(reply).filter(n => /^index-.*\.json$/.test(n)).sort().pop();
      if (!index) throw new Error('CMake did not emit a file-API index');
      const readReply = name => {
        const p = rbPath.resolve(reply, name);
        if (!beneath(reply, p)) throw new Error('Invalid CMake file-API path');
        return JSON.parse(rbFs.readFileSync(p, 'utf8'));
      };
      const obj = readReply(index).objects.find(o => o.kind === 'codemodel' && o.version.major === 2);
      if (!obj) throw new Error('CMake codemodel-v2 reply missing');
      const configs = readReply(obj.jsonFile).configurations;
      const config = configs.find(c => c.name === profile) || (configs.length === 1 ? configs[0] : null);
      if (!config) throw new Error(`CMake configuration not found: ${profile}`);
      for (const target of config.targets) {
        const details = readReply(target.jsonFile);
        if (!['EXECUTABLE', 'STATIC_LIBRARY', 'SHARED_LIBRARY', 'MODULE_LIBRARY'].includes(details.type)) continue;
        for (const artifact of details.artifacts || []) {
          const p = inside(artifact.path);
          // Retrieve complete macOS bundles instead of only their inner executable.
          const parts = rbPath.relative(build, p).split(rbPath.sep);
          const app = parts.findIndex(s => /\.(?:app|framework|bundle|plugin|xpc)$/.test(s));
          found.push(app >= 0 ? rbPath.join(build, ...parts.slice(0, app + 1)) : p);
        }
      }
    }
  } else if (kind === 'cargo') {
    const manifest = rbPath.join(source, 'Cargo.toml');
    const metadata = JSON.parse(await run('cargo', ['metadata', '--format-version', '1', '--no-deps', '--manifest-path', manifest], { capture: true }));
    const members = new Set(metadata.workspace_members);
    const args = ['build', '--workspace', '--manifest-path', manifest, '--target-dir', build, '--jobs', String(jobs), '--message-format=json-render-diagnostics'];
    args.push(...targetFlags.cargo);
    if (profile === 'Release') args.push('--release');
    await run('cargo', args, { onLine: line => {
      if (!line.trim()) return;
      let msg;
      try { msg = JSON.parse(line); } catch { log(line + '\n'); return; }
      if (msg.reason === 'compiler-message' && msg.message.rendered) log(msg.message.rendered);
      else if (msg.reason === 'compiler-artifact' && members.has(msg.package_id) && !msg.profile.test && !msg.target.kind.includes('custom-build')) {
        if (msg.executable) found.push(msg.executable);
        for (const file of msg.filenames || []) if (/\.(?:rlib|a|lib|dll|dylib|so(?:\.\d+)*)$/i.test(file)) found.push(file);
        log(`[cargo] ${msg.target.name}${msg.fresh ? ' (fresh)' : ''}\n`);
      }
    } });
  } else {
    const manifestName = '.remote-ninja-inputs.json';
    const statePath = rbPath.join(build, manifestName);
    const old = rbFs.existsSync(statePath) ? JSON.parse(rbFs.readFileSync(statePath, 'utf8')) : [];
    if (!Array.isArray(old) || !old.every(p => typeof p === 'string' && !rbPath.isAbsolute(p))) throw new Error('Invalid Ninja input manifest');
    const inputs = [];
    const walk = (dir, rel = '') => {
      for (const item of rbFs.readdirSync(dir, { withFileTypes: true })) {
        const r = rel ? rel + '/' + item.name : item.name;
        if (r === manifestName) throw new Error(`Reserved input name: ${manifestName}`);
        const src = rbPath.join(dir, item.name);
        if (item.isSymbolicLink()) throw new Error(`Standalone Ninja source symlinks are unsupported: ${src}`);
        if (item.isDirectory()) walk(src, r);
        else if (item.isFile()) inputs.push(r);
      }
    };
    walk(source);
    const safeDestination = rel => {
      const dst = inside(rel);
      let cur = rbPath.dirname(dst);
      while (cur !== build) {
        if (rbFs.existsSync(cur) && !beneath(build, rbFs.realpathSync(cur))) throw new Error(`Ninja destination directory escapes build: ${cur}`);
        cur = rbPath.dirname(cur);
      }
      if (rbFs.existsSync(dst) && rbFs.lstatSync(dst).isSymbolicLink()) throw new Error(`Ninja input destination is a symlink: ${dst}`);
      return dst;
    };
    const current = new Set(inputs);
    for (const rel of old) if (!current.has(rel)) {
      const dst = safeDestination(rel);
      if (rbFs.existsSync(dst)) {
        if (!rbFs.statSync(dst).isFile()) throw new Error(`Former Ninja input is not a file: ${dst}`);
        rbFs.unlinkSync(dst);
        let dir = rbPath.dirname(dst);
        while (dir !== build && !rbFs.readdirSync(dir).length) { rbFs.rmdirSync(dir); dir = rbPath.dirname(dir); }
      }
    }
    for (const rel of inputs) {
      const src = rbPath.join(source, rel), dst = safeDestination(rel);
      rbFs.mkdirSync(rbPath.dirname(dst), { recursive: true });
      const stat = rbFs.statSync(src);
      if (!rbFs.existsSync(dst) || !rbFs.statSync(dst).isFile() || stat.size !== rbFs.statSync(dst).size || !rbFs.readFileSync(src).equals(rbFs.readFileSync(dst))) rbFs.copyFileSync(src, dst);
      if (process.platform !== 'win32') rbFs.chmodSync(dst, stat.mode & 0o777);
    }
    rbFs.writeFileSync(statePath, JSON.stringify(inputs, null, 2) + '\n');
    if (!rbFs.existsSync(rbPath.join(build, 'build.ninja'))) throw new Error('Standalone Ninja requires build.ninja at the source root');
    await run('ninja', ['-C', build, '-j', String(jobs)], { cwd: build });
    if (!artifacts.length) {
      const targets = await run('ninja', ['-C', build, '-t', 'targets', 'all'], { cwd: build, capture: true });
      for (const line of targets.split(/\r?\n/)) {
        const n = line.lastIndexOf(': ');
        if (n < 0) continue;
        const rel = line.slice(0, n);
        const p = inside(rel);
        if (!current.has(rbPath.relative(build, p).split(rbPath.sep).join('/')) && rbFs.existsSync(p) && !/\.(?:o|obj|d|pch|gch|rsp|tmp|stamp)$/i.test(p)) found.push(p);
      }
    }
  }
  const results = [...new Set((artifacts.length ? artifacts : found).map(checkArtifact))].sort();
  const compact = results.filter(p => !results.some(parent => parent !== p && rbFs.statSync(parent).isDirectory() && beneath(parent, p)));
  if (!compact.length) throw new Error('Build succeeded but no deliverable artifacts were found; set artifacts to exact paths relative to the build directory');
  return compact;
}
