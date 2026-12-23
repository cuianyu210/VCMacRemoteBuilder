'use strict';
// build.cjs + worker.cjs run in one SSH session. stdout carries only protocol data.
const fs = require('node:fs'), os = require('node:os'), path = require('node:path');
const crypto = require('node:crypto'), { spawnSync } = require('node:child_process');
const join = path.join;
const fail = s => { throw new Error(s); };
function write(fd, data) {
  const b = Buffer.isBuffer(data) ? data : Buffer.from(data);
  for (let i=0; i < b.length;) {
    const n = fs.writeSync(fd, b, i, b.length-i);
    if (!n) fail('Short write');
    i += n;
  }
}
const log = s => write(2, s);
const msg = o => write(1, 'MB1 ' + JSON.stringify(o) + '\n');
// Only an explicit, one-shot decision for this exact signed build can proceed.
async function vcConfirmInstall(data) {
  const request = crypto.randomUUID();
  msg({type:'device',data:{...data,request}});
  return await new Promise(resolve => {
    const input=process.stdin;
    let buffer='',settled=false;
    const done=accepted=>{
      if(settled)return;
      settled=true;clearTimeout(timer);input.pause();
      input.off('data',read);input.off('end',cancel);input.off('error',cancel);
      if(typeof input.unref==='function')input.unref();
      resolve(accepted);
    };
    const cancel=()=>done(false);
    const timer=setTimeout(cancel,180000);
    const read=data=>{
      buffer+=data;
      if(buffer.length>1024)return cancel();
      if(!buffer.includes('\n'))return;
      try{
        const answer=JSON.parse(buffer.trim());
        done(answer.op==='installDecision' && answer.request===request && answer.allow===true);
      }catch{cancel();}
    };
    input.setEncoding('utf8');input.on('data',read);input.once('end',cancel);input.once('error',cancel);input.resume();
  });
}
function read(b, n) {
  for (let i=0; i<n;) {
    const r=fs.readSync(0, b, i, n-i, null);
    if (!r) fail('Source stream interrupted');
    i+=r;
  }
}
function readRequest() {
  let b=Buffer.alloc(4); read(b,4);
  const n=b.readUInt32BE();
  if (n<2 || n>64*1024*1024) fail('Manifest size out of range');
  b=Buffer.alloc(n); read(b,n);
  return JSON.parse(b.toString('utf8'));
}
const stat = p => fs.lstatSync(p,{throwIfNoEntry:false});
function directory(p) {
  if (!stat(p)) { try { fs.mkdirSync(p,{mode:0o700}); } catch(e) { if(e.code!=='EEXIST') throw e; } }
  if (!stat(p)?.isDirectory()) fail('Not an isolated directory: '+p);
  return p;
}
function checkParents(p, parts) {
  for (const name of parts.slice(0,-1)) {
    p=join(p,name);
    const s=stat(p);
    if (!s || s.isFile()) return false;
    if (!s.isDirectory()) fail('Unsafe mirror path: '+p);
  }
  return true;
}
const chunk = Buffer.alloc(256*1024);
function digest(file, send=false) {
  const hash=crypto.createHash('sha256'), fd=fs.openSync(file,'r');
  try {
    for (;;) {
      const n=fs.readSync(fd,chunk,0,chunk.length,null);
      if (!n) break;
      const part=chunk.subarray(0,n);
      hash.update(part); if(send) write(1,part);
    }
  } finally { fs.closeSync(fd); }
  return hash.digest('hex');
}
function receive(file, item) {
  const fd=fs.openSync(file,'wx',item.exec?0o700:0o600);
  const hash=crypto.createHash('sha256');
  try {
    for (let left=item.size; left>0;) {
      const n=Math.min(chunk.length,left);
      read(chunk,n); const b=chunk.subarray(0,n);
      write(fd,b); hash.update(b); left-=n;
    }
  } finally { fs.closeSync(fd); }
  if (hash.digest('hex')!==item.hash) fail('File changed during upload: '+item.name);
}
function syncFiles(root,source,files,tmp) {
  const next=directory(join(tmp,'next'));
  const seen=new Set(), need=[];
  for (const [i,f] of files.entries()) {
    const parts=f.name.split('/');
    if (!Number.isSafeInteger(f.size) || f.size<0 || !/^[a-f0-9]{64}$/.test(f.hash) ||
        parts.some(c=>!c || c==='.' || c==='..' || /[\\:\x00-\x1f]/.test(c))) fail('Invalid source path or size');
    const key=f.name.normalize('NFC').toLowerCase();
    if (seen.has(key)) fail('Case or Unicode collision: '+f.name);
    seen.add(key);
    const old=join(source,...parts), dest=join(next,...parts);
    fs.mkdirSync(path.dirname(dest),{recursive:true,mode:0o700});
    const s=checkParents(source,parts) && stat(old);
    if (s && s.isFile() && s.size===f.size && (process.platform==='win32' || Boolean(s.mode & 0o100)===f.exec) && digest(old)===f.hash) {
      fs.linkSync(old,dest); // preserve exact inode mtime for Ninja and Cargo
    } else need.push(i);
  }
  msg({type:'need',need});
  for (const i of need) receive(join(next,files[i].name),files[i]);
  // Never merge into the user's own checkout. Replace only our disposable mirror.
  const old=join(tmp,'previous');
  fs.renameSync(source,old);
  try { fs.renameSync(next,source); }
  catch(e) { fs.renameSync(old,source); throw e; }
  fs.rmSync(old,{recursive:true});
  log('[sync] '+need.length+'/'+files.length+' files uploaded; mirror ready\n');
}
function acquire(root) {
  const file=join(root,'.lock');
  try {
    fs.writeFileSync(file,String(process.pid),{flag:'wx',mode:0o600});
  } catch (e) {
    if(e.code!=='EEXIST') throw e;
    fail('Another job owns this mirror. If interrupted, verify no active job before moving '+file+' aside.');
  }
  return file;
}
async function main() {
  process.umask(0o077);
  const o=readRequest();
  if (o.action==='devices') {
    const devices=await vcDevices();
    msg({type:'device',data:{event:'devices',devices}});
    msg({type:'sessionEnd',action:o.action,kind:o.kind}); return;
  }
  if (!/^p-[a-f0-9]{20}$/.test(o.id) || !['cmake','ninja','cargo','macapp','ios','ioscheck'].includes(o.kind) ||
      !['Debug','Release'].includes(o.profile) || !['build','sync','retire','preview','debug','logs','siminstall','deploy'].includes(o.action)) fail('Bad request');
  const interactive=['preview','debug','logs','siminstall','deploy'].includes(o.action);
  if(interactive && (!['macapp','ios','ioscheck'].includes(o.kind)||o.profile!=='Debug')) fail('Invalid debug mode');
  if(o.action==='siminstall' && (o.kind!=='ioscheck'||!o.device||typeof o.device.launch!=='boolean'||Object.keys(o.device).length!==1))fail('模拟器安装参数无效');
  if(o.action==='deploy') {
    if(o.kind!=='ios')fail('真机部署需要选择 iOS 项目');
    dvRequest(o.device);
  }
  const library=directory(join(os.homedir(),'Library'));
  const cache=directory(join(library,'Caches'));
  const base=directory(join(cache,'WinMacBuild-v1'));
  let root=join(base,o.id);
  const marker=join(root,'.managed');
  if(!stat(root)) {
    if(o.action==='retire') fail('No mirror at '+root);
    fs.mkdirSync(root,{mode:0o700});
    fs.writeFileSync(marker,o.id,{flag:'wx',mode:0o600});
  }
  if (!stat(root).isDirectory() || !stat(marker)?.isFile() || fs.readFileSync(marker,'utf8')!==o.id)
    fail('Refusing to touch unmanaged directory: '+root);
  let lock=acquire(root), tmp;
  try {
    if(o.action==='retire') {
      const to=root+'.retired-'+Date.now();
      fs.renameSync(root,to); lock=join(to,'.lock');
      msg({type:'retired',path:to}); return;
    }
    if (!Array.isArray(o.files) || !o.files.length) fail('Empty project');
    const source=directory(join(root,'src'));
    tmp=fs.mkdtempSync(join(root,'.job-'));
    syncFiles(root,source,o.files,tmp);
    if (o.action==='sync') { msg({type:'synced',path:source}); return; }
    const apple=['macapp','ios','ioscheck'].includes(o.kind);
    const mobile=o.kind==='ios'||o.kind==='ioscheck';
    if(mobile && o.iosMin) abVersion(o.iosMin,'最低 iOS 版本');
    const spec=mobile?{tag:'arm64-iOS'+(o.iosMin||'project'),arch:'arm64',minOS:o.iosMin||''}:targetSpec(o.targetArch,o.minOS);
    const identity=apple?'-'+crypto.createHash('sha256').update(JSON.stringify([o.projectFile,o.scheme])).digest('hex').slice(0,12):'';
    const key=interactive?(o.action==='deploy'?'ios-device':mobile?'simulator':'desktop')+'-Debug-'+process.arch+identity:o.kind+'-'+o.profile+'-'+spec.tag+identity;
    const build=fs.realpathSync(directory(join(root,key)));
    const targetFlags=!apple&&process.platform==='darwin'?prepareMacTarget({spec,kind:o.kind,root,log}):undefined;
    const outputs=apple?await runApple({...o,source,build,log}):await runBuild({...o,source,build,log,targetFlags});
    if(interactive){
      msg({type:'sessionEnd',action:o.action,kind:o.kind});
      return;
    }
    const names=outputs.map(f=>{
      const rel=path.relative(build,f);
      if (!rel || rel==='..' || rel.startsWith('..'+path.sep) || path.isAbsolute(rel)) fail('Artifact is outside target directory: '+f);
      return './'+rel.split(path.sep).join('/');
    });
    const archive=join(tmp,'artifacts.tar.gz');
    const tar=process.platform==='darwin'?'/usr/bin/tar':'tar';
    const res=spawnSync(tar,['-czf',archive,'-C',build,'--',...names],
      {stdio:['ignore','ignore','inherit'],env:{...process.env,COPYFILE_DISABLE:'1'},windowsHide:true});
    if (res.error) throw res.error;
    if (res.status!==0) fail('tar failed (exit='+res.status+')');
    const sha256=digest(archive);
    msg({type:'archive',size:fs.statSync(archive).size,sha256,names,platform:process.platform,targetPlatform:mobile?'iOS':'macOS',kind:o.kind,hostArch:process.arch,arch:spec.arch,minOS:spec.minOS,build});
    if(digest(archive,true)!==sha256) fail('Archive changed during transfer');
  } finally {
    try { if(tmp) fs.rmSync(tmp,{recursive:true,force:true}); } finally { fs.unlinkSync(lock); }
  }
}
main().catch(e=>{
  process.exitCode=1;
  log('[VCMacRemoteBuilder] '+e.message+'\n');
  msg({type:'error',message:e.message});
});
