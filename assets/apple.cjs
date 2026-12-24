// Concatenated into the SSH worker. Only log() may write build output.
const abFs = require('node:fs');
const abPath = require('node:path');
const abSpawn = require('node:child_process').spawn;

function abBelow(root, item) {
  const rel = abPath.relative(root, item);
  return rel !== '' && rel !== '..' && !rel.startsWith('..' + abPath.sep) && !abPath.isAbsolute(rel);
}
function abVersion(value, label) {
  if (typeof value !== 'string' || !/^\d{1,3}\.\d{1,2}(?:\.\d{1,2})?$/.test(value) || Number(value.split('.')[0]) < 1)
    throw Error(label + '应为 15.0、13.0 或 13.1.2 这样的版本号。');
  return value.split('.').map(Number);
}
function abNewer(actual, requested) {
  const a = abVersion(actual, '产物版本'), b = abVersion(requested, '目标版本');
  for (let i = 0; i < 3; ++i) if ((a[i] || 0) !== (b[i] || 0)) return (a[i] || 0) > (b[i] || 0);
  return false;
}
function abTree(root) {
  const realRoot = abFs.realpathSync(root), seen = new Set();
  function walk(p) {
    const st = abFs.lstatSync(p), real = abFs.realpathSync(p);
    if (real !== realRoot && !abBelow(realRoot, real)) throw Error('产物中的链接指向包外：' + p);
    if (st.isSymbolicLink() && abPath.isAbsolute(abFs.readlinkSync(p))) throw Error('产物含不可移植的绝对链接：' + p);
    if (seen.has(real)) return;
    seen.add(real);
    const target = abFs.statSync(p);
    if (target.isDirectory()) for (const name of abFs.readdirSync(p)) walk(abPath.join(p, name));
    else if (!target.isFile()) throw Error('产物含不支持的特殊文件：' + p);
  }
  walk(root);
}
// Inspect the central directory before extraction. iOS bundles should not need
// Unix symlinks; rejecting them prevents an archive from redirecting extraction.
function abValidateZip(file) {
  const fd = abFs.openSync(file, 'r');
  const readAt = (length, position) => {
    const b = Buffer.alloc(length);
    let n = 0;
    while (n < length) {
      const got = abFs.readSync(fd, b, n, length - n, position + n);
      if (!got) throw Error('IPA ZIP 目录被截断。');
      n += got;
    }
    return b;
  };
  try {
    const size = abFs.fstatSync(fd).size;
    if (size < 22) throw Error('导出的 IPA 不是完整 ZIP。');
    const tailSize = Math.min(size, 65557), tail = readAt(tailSize, size - tailSize);
    let eocd = -1;
    for (let i = tail.length - 22; i >= 0; --i)
      if (tail.readUInt32LE(i) === 0x06054b50 && i + 22 + tail.readUInt16LE(i + 20) === tail.length) { eocd = i; break; }
    if (eocd < 0) throw Error('IPA 缺少 ZIP 中央目录。');
    const count = tail.readUInt16LE(eocd + 10), bytes = tail.readUInt32LE(eocd + 12), offset = tail.readUInt32LE(eocd + 16);
    if (tail.readUInt16LE(eocd + 4) || tail.readUInt16LE(eocd + 6) || tail.readUInt16LE(eocd + 8) !== count)
      throw Error('不支持分卷 IPA。');
    if (count === 65535 || bytes === 0xffffffff || offset === 0xffffffff)
      throw Error('此版本暂不解包 ZIP64 IPA，请减少产物体积或文件数量。');
    if (!count || bytes > 64 * 1024 * 1024 || offset + bytes > size - tailSize + eocd)
      throw Error('IPA ZIP 目录范围无效。');
    const directory = readAt(bytes, offset), names = new Set();
    let at = 0, total = 0;
    for (let i = 0; i < count; ++i) {
      if (at + 46 > bytes || directory.readUInt32LE(at) !== 0x02014b50) throw Error('IPA ZIP 项无效。');
      const nameLen = directory.readUInt16LE(at + 28), extraLen = directory.readUInt16LE(at + 30), commentLen = directory.readUInt16LE(at + 32);
      const end = at + 46 + nameLen + extraLen + commentLen;
      if (end > bytes) throw Error('IPA ZIP 文件名被截断。');
      const name = directory.subarray(at + 46, at + 46 + nameLen).toString('utf8');
      const clean = name.replace(/\/$/, ''), parts = clean.split('/');
      if (!clean || /[\\:\x00-\x1f\x7f]/.test(clean) || parts.some(p => !p || p === '.' || p === '..') || abPath.posix.isAbsolute(clean))
        throw Error('IPA 含不安全的文件名：' + name);
      const key = clean.normalize('NFC').toLowerCase();
      if (names.has(key)) throw Error('IPA 文件路径重复或大小写冲突：' + name);
      names.add(key);
      const mode = directory.readUInt32LE(at + 38) >>> 16, type = mode & 0xf000;
      if (type && type !== 0x8000 && type !== 0x4000) throw Error('IPA 含链接或特殊文件：' + name);
      if (directory.readUInt16LE(at + 8) & 1) throw Error('不支持加密 IPA。');
      const unpacked = directory.readUInt32LE(at + 24), packed = directory.readUInt32LE(at + 20);
      if (unpacked === 0xffffffff || packed === 0xffffffff) throw Error('暂不支持 ZIP64 IPA 项。');
      const localOffset = directory.readUInt32LE(at + 42);
      if (localOffset === 0xffffffff || localOffset + 30 > offset || directory.readUInt16LE(at + 34)) throw Error('IPA ZIP 数据范围无效。');
      const local = readAt(30, localOffset);
      if (local.readUInt32LE(0) !== 0x04034b50 || local.readUInt16LE(6) !== directory.readUInt16LE(at + 8) || local.readUInt16LE(8) !== directory.readUInt16LE(at + 10)) throw Error('IPA ZIP 本地目录与中央目录不一致。');
      const localNameLength = local.readUInt16LE(26), localExtraLength = local.readUInt16LE(28);
      if (localNameLength !== nameLen || localOffset + 30 + localNameLength + localExtraLength + packed > offset || !readAt(localNameLength, localOffset + 30).equals(directory.subarray(at + 46, at + 46 + nameLen))) throw Error('IPA ZIP 文件名或数据范围不一致。');
      total += unpacked;
      if (total > 64 * 1024 ** 3) throw Error('IPA 展开体积超过 64 GiB。');
      at = end;
    }
    if (at !== bytes) throw Error('IPA ZIP 目录存在未识别数据。');
    if (![...names].some(n => /^payload\/[^/]+\.app\//.test(n))) throw Error('IPA 不含 Payload/*.app。');
  } finally { abFs.closeSync(fd); }
}

async function runApple({ kind, profile, jobs, source, build, log, targetArch = 'arm64', minOS = '13.0', scheme = '', projectFile = '', exportPlist = '', iosMin = '', action='build', breakFile='', breakLine=0, device }) {
  const session = ['preview', 'debug', 'logs', 'siminstall'].includes(action);
  const deploy = action === 'deploy';
  const simulator = session && kind !== 'macapp';
  if (session && profile !== 'Debug') throw Error('预览、日志与单步调试必须使用 Debug 配置。');
  if (action === 'siminstall' && kind !== 'ioscheck') throw Error('模拟器安装必须选择 iOS 模拟器 / Debug，不会改为真机部署。');
  if (deploy && (kind !== 'ios' || profile !== 'Debug')) throw Error('真机开发部署只支持 iOS / Debug，不使用分发 IPA。');
  if (!session && !deploy && action !== 'build') throw Error('未知 Apple 构建操作。');
  if (!['macapp', 'ios', 'ioscheck'].includes(kind)) throw Error('未知 Apple 构建方式。');
  if (!['Debug', 'Release'].includes(profile) || !Number.isInteger(jobs) || jobs < 1 || jobs > 128) throw Error('请检查构建配置和并行任务数。');
  if (typeof log !== 'function' || ![source, build].every(p => typeof p === 'string' && abPath.isAbsolute(p))) throw Error('源码和构建目录必须为绝对路径。');
  if (process.platform !== 'darwin') throw Error('Xcode 项目构建必须在 macOS 上运行。');
  if (session && kind === 'macapp') {
    targetArch = process.arch === 'arm64' ? 'arm64' : 'x86_64';
    log('[调试] 使用远程 Mac 的本机架构：' + targetArch + '\n');
  }
  source = abFs.realpathSync(source); build = abFs.realpathSync(build);
  if (![source, build].every(p => abFs.statSync(p).isDirectory()) || source === build || abBelow(source, build) || abBelow(build, source)) throw Error('源码与构建目录必须相互独立。');
  if (kind === 'macapp') {
    if (!['arm64', 'x86_64'].includes(targetArch)) throw Error('macOS 架构必须是 arm64 或 x86_64。');
    abVersion(minOS, '最低 macOS 版本');
    if (targetArch === 'arm64' && Number(minOS.split('.')[0]) < 11) throw Error('arm64 至少需要 macOS 11.0。');
  } else if (iosMin) abVersion(iosMin, '最低 iOS 版本');
  for (const text of [scheme, projectFile, exportPlist]) if (typeof text !== 'string' || /[\x00-\x1f]/.test(text)) throw Error('项目、scheme 或导出配置包含无效字符。');
  const env = { ...process.env };
  // The activated DevKit may force a desktop-only Zig compiler. Xcode selects
  // its own toolchain, SDK and deployment target for each Apple platform.
  for(const k of ['CC','CXX','AR','LD','RANLIB','SDKROOT','ARCHS','CFLAGS','CXXFLAGS','LDFLAGS','MACOSX_DEPLOYMENT_TARGET','IPHONEOS_DEPLOYMENT_TARGET']) delete env[k];
  if (!env.DEVELOPER_DIR && abFs.existsSync('/Applications/Xcode.app/Contents/Developer')) env.DEVELOPER_DIR = '/Applications/Xcode.app/Contents/Developer';
  const physicalRequest = deploy ? dvRequest(device) : null;
  const physical = deploy ? await dvSelected(physicalRequest.id, env) : null;
  const redact = text => physical ? dvRedact(text, [physical.core, physical.udid]) : text;
  if (deploy) log('[真机] 已重新核对所选设备：' + physical.public.name + ' · ' + physical.public.model + '\n');
  const run = (exe, args, quiet = false) => new Promise((resolve, reject) => {
    log(redact('$ ' + exe + ' ' + args.map(a => JSON.stringify(a)).join(' ') + '\n'));
    const child = abSpawn(exe, args, { cwd: source, env, stdio: ['ignore', 'pipe', 'pipe'] });
    let stdout = '', stderr = '', tooLarge = false;
    const pendingLogs = { out: '', err: '' };
    const streamLog = (key, s, flush = false) => {
      if (!physical) { if (s) log(s); return; }
      pendingLogs[key] += s;
      let end = flush ? pendingLogs[key].length : pendingLogs[key].lastIndexOf('\n') + 1;
      if (pendingLogs[key].length > 1024 * 1024) end = Math.max(end, pendingLogs[key].length - 256);
      if (end) { log(redact(pendingLogs[key].slice(0, end))); pendingLogs[key] = pendingLogs[key].slice(end); }
    };
    child.stdout.setEncoding('utf8'); child.stderr.setEncoding('utf8');
    child.stdout.on('data', s => { if (!quiet) {streamLog('out', s);return;} if (stdout.length < 64 * 1024 * 1024) stdout += s; else { tooLarge = true; child.kill(); } });
    child.stderr.on('data', s => { streamLog('err', s); if (stderr.length < 8 * 1024 * 1024) stderr += s; });
    child.on('error', e => reject(Error('无法启动 Apple 工具：' + exe + '；' + e.message)));
    child.on('close', (code, signal) => {
      streamLog('out', '', true); streamLog('err', '', true);
      if (tooLarge) reject(Error('Apple 工具输出超过限制。'));
      else if (code !== 0 && deploy) reject(dvFailure(stdout + '\n' + stderr, 'Xcode 开发构建'));
      else if (code !== 0) reject(Error(redact(abPath.basename(exe) + ' 失败（退出码 ' + code + (signal ? '，信号 ' + signal : '') + '）。' + (quiet ? stdout.slice(-500) : '') + stderr.slice(-350))));
      else resolve({ stdout, stderr });
    });
  });
  const json = output => {
    const text = output.stdout.trim();
    try { return JSON.parse(text); } catch { throw Error('Apple 工具未返回可解析 JSON，请查看日志。'); }
  };
  const relative = (text, label) => {
    const rel = text.replace(/\\/g, '/');
    if (!rel || abPath.posix.isAbsolute(rel) || abPath.win32.isAbsolute(rel) || rel.split('/').some(p => p === '..' || p === '')) throw Error(label + '必须是源码目录内的相对路径。');
    const p = abPath.resolve(source, rel);
    if (!abFs.existsSync(p)) throw Error(label + '不存在：' + rel);
    if (!abBelow(source, p) || !abBelow(source, abFs.realpathSync(p))) throw Error(label + '指向源码目录外。');
    return p;
  };
  const found = { workspaces: [], projects: [] };
  if (!projectFile) {
    const skip = new Set(['.git', 'Pods', 'Carthage', 'node_modules', 'DerivedData', 'build', 'target', '.swiftpm']);
    const walk = (dir, depth) => {
      if (depth > 8) return;
      for (const item of abFs.readdirSync(dir, { withFileTypes: true })) {
        if (!item.isDirectory() || item.isSymbolicLink() || skip.has(item.name)) continue;
        const p = abPath.join(dir, item.name);
        if (item.name.endsWith('.xcworkspace')) found.workspaces.push(p);
        else if (item.name.endsWith('.xcodeproj')) found.projects.push(p);
        else walk(p, depth + 1);
      }
    };
    walk(source, 0);
    const list = found.workspaces.length ? found.workspaces : found.projects;
    if (list.length !== 1) throw Error(list.length ? '找到多个 Xcode 项目，请指定相对路径：' + list.map(p => abPath.relative(source, p)).join('、') : '未找到 .xcworkspace 或 .xcodeproj；请提供项目相对路径。');
    projectFile = abPath.relative(source, list[0]);
  }
  const project = relative(projectFile, '项目路径');
  if (!abFs.statSync(project).isDirectory() || !/\.(xcworkspace|xcodeproj)$/.test(project)) throw Error('项目路径应指向 .xcworkspace 或 .xcodeproj 目录。');
  const selector = [project.endsWith('.xcworkspace') ? '-workspace' : '-project', project];
  await run('/usr/bin/xcrun', ['--find', 'xcodebuild'], true);
  const listing = json(await run('/usr/bin/xcrun', ['xcodebuild', ...selector, '-list', '-json'], true));
  const schemes = (listing.workspace || listing.project || {}).schemes || [];
  if (!scheme) {
    const preferred = abPath.basename(project).replace(/\.(xcworkspace|xcodeproj)$/, '');
    scheme = schemes.includes(preferred) ? preferred : schemes.length === 1 ? schemes[0] : '';
  }
  if (!scheme || !schemes.includes(scheme)) throw Error('请指定可用的共享 scheme：' + schemes.join('、'));
  let exportOptions;
  if (kind === 'ios' && !session && !deploy) {
    exportOptions = relative(exportPlist || 'ExportOptions.plist', 'ExportOptions.plist');
    if (!abFs.statSync(exportOptions).isFile()) throw Error('签名 IPA 导出需要 ExportOptions.plist 文件。');
    const options = json(await run('/usr/bin/plutil', ['-convert', 'json', '-o', '-', exportOptions], true));
    if (options.destination && options.destination !== 'export') throw Error('ExportOptions.plist 的 destination 必须为 export；此操作只生成本地 IPA，不执行上传。');
    log('[签名] 沿用项目与 Mac 上已有证书、描述文件；不会添加账号或启用自动签名更新。\n');
  }
  const staging = abFs.mkdtempSync(abPath.join(build, 'apple-'));
  const sim = simulator ? await vcPrepareSimulator({ build, env, log, run, iosMin }) : null;
  const derived = deploy ? abPath.join(staging, 'DerivedData') : abPath.join(build, simulator ? 'DerivedData-Simulator-Debug' : 'DerivedData');
  if (abFs.existsSync(derived)) { if (abFs.lstatSync(derived).isSymbolicLink() || !abFs.statSync(derived).isDirectory()) throw Error('DerivedData 不是独立目录。'); }
  else abFs.mkdirSync(derived, { mode: 0o700 });
  log('[构建目录] ' + staging + '\n');
  const common = ['xcodebuild', ...selector, '-scheme', scheme, '-configuration', profile, '-derivedDataPath', derived, '-jobs', String(jobs)];
  // Xcode's debug dylib trampoline hides main from the standalone LLDB target.
  // Override only this debug invocation; never rewrite the user's project.
  if (action === 'debug') common.push('ENABLE_DEBUG_DYLIB=NO');
  const platform = simulator ? 'iPhoneSimulator' : kind === 'macapp' ? 'MacOSX' : 'iPhoneOS';
  if (kind === 'macapp') common.push('-sdk', 'macosx', '-destination', 'generic/platform=macOS', 'ARCHS=' + targetArch, 'ONLY_ACTIVE_ARCH=NO', 'MACOSX_DEPLOYMENT_TARGET=' + minOS);
  else if (simulator) {
    common.push('-sdk', 'iphonesimulator', '-destination', 'platform=iOS Simulator,id=' + sim.udid, 'ARCHS=' + sim.arch, 'ONLY_ACTIVE_ARCH=NO', 'CODE_SIGN_IDENTITY=-', 'CODE_SIGNING_ALLOWED=YES');
    if (iosMin) common.push('IPHONEOS_DEPLOYMENT_TARGET=' + iosMin);
  } else if (deploy) {
    common.push('-sdk', 'iphoneos', '-destination', 'platform=iOS,id=' + physical.udid, 'ARCHS=arm64', 'ONLY_ACTIVE_ARCH=NO', 'CODE_SIGNING_ALLOWED=YES', 'CODE_SIGNING_REQUIRED=YES', 'CODE_SIGN_IDENTITY=Apple Development');
    if (iosMin) common.push('IPHONEOS_DEPLOYMENT_TARGET=' + iosMin);
    if (physicalRequest.team) common.push('DEVELOPMENT_TEAM=' + physicalRequest.team);
    if (physicalRequest.bundle) common.push('PRODUCT_BUNDLE_IDENTIFIER=' + physicalRequest.bundle);
    if (physicalRequest.provision) common.push('-allowProvisioningUpdates', '-allowProvisioningDeviceRegistration');
    log(physicalRequest.provision ? '[签名] 已明确允许 Xcode 更新开发描述文件及注册所选设备。\n' : '[签名] 仅使用 Mac 现有开发证书与描述文件，不自动注册设备。\n');
  } else {
    common.push('-sdk', 'iphoneos', '-destination', 'generic/platform=iOS', 'ARCHS=arm64', 'ONLY_ACTIVE_ARCH=NO');
    if (iosMin) common.push('IPHONEOS_DEPLOYMENT_TARGET=' + iosMin);
    if (kind === 'ioscheck') common.push('CODE_SIGNING_ALLOWED=NO', 'CODE_SIGNING_REQUIRED=NO', 'CODE_SIGN_IDENTITY=');
  }
  if (session && kind === 'macapp') common.push('CODE_SIGN_IDENTITY=-', 'CODE_SIGNING_ALLOWED=YES');
  const plist = async file => json(await run('/usr/bin/plutil', ['-convert', 'json', '-o', '-', file], true));
  const contained = (p, root = build) => {
    if (!abBelow(root, p) || !abBelow(root, abFs.realpathSync(p))) throw Error('产物路径越出专用构建目录：' + p);
    return p;
  };
  const appInfo = async (app, signed = false) => {
    contained(app); abTree(app);
    if (!abFs.statSync(app).isDirectory() || !app.endsWith('.app')) throw Error('未找到有效 .app 目录。');
    const mac = kind === 'macapp', info = await plist(abPath.join(app, mac ? 'Contents/Info.plist' : 'Info.plist'));
    const executable = info.CFBundleExecutable;
    if (info.CFBundlePackageType !== 'APPL' || typeof executable !== 'string' || !executable || /[\\/\x00-\x1f]/.test(executable) || executable === '.' || executable === '..') throw Error('App 的 Info.plist 缺少有效应用标识或可执行文件。');
    if (Array.isArray(info.CFBundleSupportedPlatforms) && !info.CFBundleSupportedPlatforms.includes(platform)) throw Error('App 平台不是 ' + platform + '。');
    const exe = contained(abPath.join(app, mac ? 'Contents/MacOS' : '', executable), app);
    const arches = (await run('/usr/bin/xcrun', ['lipo', '-archs', exe], true)).stdout.trim().split(/\s+/);
    if (!arches.includes(simulator ? sim.arch : mac ? targetArch : 'arm64')) throw Error('App 可执行文件缺少请求的设备架构。');
    const commands = (await run('/usr/bin/xcrun', ['vtool', '-show-build', exe], true)).stdout;
    const platforms = [...commands.matchAll(/\bplatform\s+(\S+)/g)].map(m => m[1]);
    const expected = simulator ? 'IOSSIMULATOR' : mac ? 'MACOS' : 'IOS';
    const wrongPlatform = simulator ? (!platforms.length || platforms.some(p => p !== 'IOSSIMULATOR' && p !== 'IOS_SIMULATOR')) : (platforms.length ? platforms.some(p => p !== expected) : !commands.includes(mac ? 'LC_VERSION_MIN_MACOSX' : 'LC_VERSION_MIN_IPHONEOS'));
    if (wrongPlatform) throw Error('Mach-O 不是请求的平台；真机、模拟器、macOS 和 Catalyst 不能互相替代。');
    const requested = mac ? minOS : iosMin;
    if (requested) {
      const versions = [...commands.matchAll(platforms.length ? /^\s*minos\s+(\d+\.\d+(?:\.\d+)?)/gm : /^\s*version\s+(\d+\.\d+(?:\.\d+)?)/gm)].map(m => m[1]);
      if (!versions.length || versions.some(v => abNewer(v, requested))) throw Error('产物最低系统版本高于请求值或无法验证。');
    }
    if (signed) {
      await run('/usr/bin/codesign', ['--verify', '--deep', '--strict', '--verbose=2', app]);
      const signature = await run('/usr/bin/codesign', ['-d', '--verbose=4', app], true);
      const details = signature.stdout + signature.stderr;
      if (/Signature=adhoc/.test(details) || !/^Authority=.+/m.test(details) || !/^TeamIdentifier=(?!not set\s*$).+/m.test(details)) throw Error('IPA 内的应用没有有效团队签名，拒绝作为可安装 IPA 返回。');
    }
    log('[产物验证] ' + abPath.basename(app) + ' · ' + expected + ' · ' + arches.join(', ') + (signed ? ' · 签名有效' : '') + '\n');
    return app;
  };
  const archivedApp = async archive => {
    // Archive plists contain NSDate fields, so converting the whole plist to JSON fails.
    const rel = (await run('/usr/bin/plutil', ['-extract','ApplicationProperties.ApplicationPath','raw','-o','-',abPath.join(archive,'Info.plist')],true)).stdout.trim();
    const products = abPath.join(archive, 'Products');
    if (typeof rel === 'string' && !abPath.isAbsolute(rel)) return contained(abPath.resolve(products, rel), products);
    const applications = abPath.join(products, 'Applications');
    const apps = abFs.readdirSync(applications).filter(n => n.endsWith('.app'));
    if (apps.length !== 1) throw Error('Archive 中的主应用不唯一；请检查 scheme 的 Archive 设置。');
    return contained(abPath.join(applications, apps[0]), products);
  };
  const portableName = name => (name.replace(/\.app$/, '').replace(/[<>:"/\\|?*\x00-\x1f]/g, '_').replace(/[. ]+$/, '').slice(0, 96) || 'Application') + '.app';
  if (kind === 'ioscheck' || session || deploy) {
    if (deploy) {
      const beforeBuild = await dvSelected(physicalRequest.id, env);
      if (beforeBuild.core !== physical.core || beforeBuild.udid !== physical.udid) throw Error('开始构建前设备身份已变化，请重新选择。');
    }
    await run('/usr/bin/xcrun', [...common, 'build']);
    const settings = json(await run('/usr/bin/xcrun', [...common, '-showBuildSettings', '-json'], true));
    let candidates = settings.filter(t => t.buildSettings && t.buildSettings.PRODUCT_TYPE === 'com.apple.product-type.application' && /\.app$/.test(t.buildSettings.FULL_PRODUCT_NAME || ''));
    if (candidates.length > 1) candidates = candidates.filter(t => t.target === scheme);
    if (candidates.length !== 1) throw Error('无法唯一识别 App target，请选择只构建一个主应用的 scheme。');
    const settingsApp = candidates[0].buildSettings;
    // Xcode reports /var/... while fs.realpathSync() resolves it to /private/var/...
    const builtPath=abFs.realpathSync(abPath.resolve(settingsApp.TARGET_BUILD_DIR, settingsApp.FULL_PRODUCT_NAME));
    const original = await appInfo(contained(builtPath));
    const output = abPath.join(staging, portableName(abPath.basename(original)));
    await run('/usr/bin/ditto', [original, output]);
    await appInfo(output);
    if (deploy) {
      const info = await plist(abPath.join(output, 'Info.plist'));
      const selected = await dvSelected(physicalRequest.id, env);
      if (selected.core !== physical.core || selected.udid !== physical.udid) throw Error('构建期间所选设备身份发生变化，请重新选择。');
      const signing = await dvValidateApp({ app: output, info, request: physicalRequest, selected, env });
      if (typeof vcConfirmInstall !== 'function') throw Error('当前工作台没有提供真机安装确认通道。');
      const approved = await vcConfirmInstall({ event: 'ready', name: selected.public.name, model: selected.public.model, os: selected.public.os,
        bundle: signing.bundle, team: signing.team, app: output, launch: physicalRequest.launch });
      if (approved !== true) throw Error('用户取消真机安装；没有向设备安装应用。');
      await appInfo(output);
      const currentInfo = await plist(abPath.join(output, 'Info.plist'));
      const checkedSigning = await dvValidateApp({ app: output, info: currentInfo, request: physicalRequest, selected, env });
      if (checkedSigning.bundle !== signing.bundle || checkedSigning.team !== signing.team) throw Error('确认后的应用签名发生变化，已取消安装。');
      const data = await dvInstallApp({ request: physicalRequest, selected, app: output, signing: checkedSigning, env });
      msg({ type: 'device', data });
      log('[真机] 安装已完成：' + data.name + ' · ' + data.bundle + (data.launched ? ' · 已启动' : data.launchError ? ' · 启动未成功，安装仍已完成' : '') + '\n');
      return [];
    }
    if (session) {
      const info = await plist(abPath.join(output, kind === 'macapp' ? 'Contents/Info.plist' : 'Info.plist'));
      if (action === 'siminstall') return await vcInstallSimulator({ app: output, info, sim, env, log, run, device });
      const exe = contained(abPath.join(output, kind === 'macapp' ? 'Contents/MacOS' : '', info.CFBundleExecutable), output);
      return await vcRunSession({ app: output, exe, info, sim, staging, source, env, log, action, breakFile, breakLine, run });
    }
    const zip = output.slice(0, -4) + '-unsigned.zip';
    await run('/usr/bin/ditto', ['-c', '-k', '--keepParent', output, zip]);
    log('[未签名] 仅用于编译检查；此 ZIP 不是 IPA，不能直接安装到 iPhone。\n');
    return [output, zip];
  }
  const archive = abPath.join(staging, 'Product.xcarchive');
  await run('/usr/bin/xcrun', [...common, '-archivePath', archive, 'archive']);
  const original = await appInfo(await archivedApp(archive));
  if (kind === 'macapp') {
    const dmgRoot = abPath.join(staging, 'dmg-root');
    abFs.mkdirSync(dmgRoot, { mode: 0o700 });
    const output = abPath.join(dmgRoot, portableName(abPath.basename(original)));
    await run('/usr/bin/ditto', [original, output]);
    await appInfo(output);
    const name = abPath.basename(output, '.app'), dmg = abPath.join(staging, name + '.dmg');
    await run('/usr/bin/hdiutil', ['create', '-volname', name, '-srcfolder', dmgRoot, '-format', 'UDZO', '-fs', 'HFS+', dmg]);
    await run('/usr/bin/hdiutil', ['verify', dmg]);
    log('[macOS] 已验证压缩 DMG；保留项目签名方式，未执行公证。\n');
    return [contained(output), contained(dmg)];
  }
  const exported = abPath.join(staging, 'export');
  abFs.mkdirSync(exported, { mode: 0o700 });
  await run('/usr/bin/xcrun', ['xcodebuild', '-exportArchive', '-archivePath', archive, '-exportPath', exported, '-exportOptionsPlist', exportOptions]);
  const ipas = abFs.readdirSync(exported).filter(n => n.toLowerCase().endsWith('.ipa'));
  if (ipas.length !== 1) throw Error('Xcode 未导出唯一 IPA。请检查 ExportOptions.plist，签名失败不会改为生成未签名 IPA。');
  const ipa = contained(abPath.join(exported, ipas[0]));
  abValidateZip(ipa);
  const extracted = abPath.join(staging, 'ipa-check');
  abFs.mkdirSync(extracted, { mode: 0o700 });
  await run('/usr/bin/ditto', ['-x', '-k', ipa, extracted]);
  const payload = abPath.join(extracted, 'Payload');
  const apps = abFs.readdirSync(payload).filter(n => n.endsWith('.app'));
  if (apps.length !== 1) throw Error('IPA 的 Payload 中必须恰好有一个主 .app。');
  await appInfo(contained(abPath.join(payload, apps[0])), true);
  log('[iOS] 已验证导出 IPA 的 Payload、真机平台和团队签名；未上传商店或安装设备。\n');
  return [ipa];
}
