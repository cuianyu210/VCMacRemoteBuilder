// Use the same embedded worker as the desktop client. No SSH or credentials.
'use strict';
const fs=require('node:fs'),os=require('node:os'),path=require('node:path');
const cp=require('node:child_process'),crypto=require('node:crypto'),assert=require('node:assert/strict');
const assets=path.resolve(__dirname,'../assets'), source=path.join(assets,'BuildCheck');
const py=JSON.stringify(fs.readFileSync(path.join(assets,'vcdebug.py'),'utf8'));
const code=Buffer.from("'use strict';\nconst vcPython="+py+";\n"+['debug.cjs','target.cjs','apple.cjs','build.cjs','worker.cjs'].map(f=>fs.readFileSync(path.join(assets,f),'utf8')).join('\n'));
const bootstrap="require('node:os').homedir=()=>process.env.TEST_GUEST;const fs=require('node:fs'),b=Buffer.alloc("+code.length+");for(let i=0;i<b.length;){let n=fs.readSync(0,b,i,b.length-i,null);if(!n)throw Error('short read');i+=n}Function('require',b.toString('utf8'))(require)";
const sha=b=>crypto.createHash('sha256').update(b).digest('hex');
const files=[], contents=[];
function visit(dir){
  for(const f of fs.readdirSync(dir,{withFileTypes:true})){
    const item=path.join(dir,f.name);
    if(f.isDirectory()){visit(item);continue;}
    const data=fs.readFileSync(item);
    files.push({name:path.relative(source,item),size:data.length,hash:sha(data),exec:false});
    contents.push(data);
  }
}
visit(source);
function test(kind,arch){
  const temp=fs.mkdtempSync(path.join(os.tmpdir(),'vc-apple-ci-'));
  try{
    const req=Buffer.from(JSON.stringify({id:'p-'+crypto.randomBytes(10).toString('hex'),action:'build',profile:'Release',
      kind,scheme:'BuildCheck',targetArch:arch,minOS:'13.0',iosMin:'',projectFile:'',jobs:3,files}));
    const size=Buffer.alloc(4);size.writeUInt32BE(req.length);
    const child=cp.spawnSync(process.execPath,['-e',bootstrap],{env:{...process.env,TEST_GUEST:temp},
      input:Buffer.concat([code,size,req,...contents]),stdio:['pipe','pipe','inherit'],maxBuffer:64*1024*1024,timeout:420000});
    if(child.error)throw child.error;
    assert.equal(child.status,0);
    const raw=child.stdout;
    const a=raw.indexOf(10),b=raw.indexOf(10,a+1);
    const metadata=JSON.parse(raw.subarray(a+5,b).toString()),archive=raw.subarray(b+1);
    assert.equal(metadata.sha256,sha(archive));assert.equal(archive.length,metadata.size);
    assert.equal(metadata.arch,arch);assert.equal(metadata.kind,kind);
    const app=metadata.names.find(n=>n.endsWith('.app')),pack=metadata.names.find(n=>n.endsWith(kind==='macapp'?'.dmg':'-unsigned.zip'));
    assert.ok(app&&pack);
    if(kind==='macapp' && process.arch===(arch==='arm64'?'arm64':'x64')){
      cp.execFileSync(path.join(metadata.build,app,'Contents/MacOS/BuildCheck'),['--self-test'],{stdio:'inherit'});
    }
    console.log('Verified',kind,arch,metadata.names,metadata.sha256);
  }finally{
    if(path.dirname(temp)===path.resolve(os.tmpdir())&&path.basename(temp).startsWith('vc-apple-ci-'))fs.rmSync(temp,{recursive:true,force:true});
  }
}
test('macapp','arm64');
test('macapp','x86_64');
test('ioscheck','arm64');
