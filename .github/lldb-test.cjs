// Deterministic source stepping in a freshly built, local-only fixture.
'use strict';
const fs=require('node:fs'), os=require('node:os'), path=require('node:path');
const cp=require('node:child_process'), assert=require('node:assert/strict');
const root=fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(),'vcmrb-lldb-')));
fs.chmodSync(root,0o700);
const join=(...s)=>path.join(root,...s);
const binary=join('Probe.app','Contents','MacOS','Probe');
const source=join('Probe.mm');
fs.mkdirSync(path.dirname(binary),{recursive:true});
fs.writeFileSync(source,[
  '#import <Foundation/Foundation.h>',
  '__attribute__((noinline)) static int sum(int x) {',
  '    int y = x + 1;',
  '    y += 2;',
  '    return y;',
  '}',
  '@interface Counter: NSObject',
  '- (int)calculate;',
  '@end',
  '@implementation Counter',
  '- (int)calculate {',
  '    int result = sum(4);',
  '    return result;',
  '}',
  '@end',
  'int main(int argc, char **argv) {',
  '  @autoreleasepool {',
  '    Counter *c = [Counter new];',
  '    int result = [c calculate];',
  '    return result == 7 ? 0 : 1;',
  '  }',
  '}',''
].join('\n'));
cp.execFileSync('/usr/bin/xcrun',['clang++','-O0','-g','-fobjc-arc','-framework','Foundation',source,'-o',binary]);
const env={...process.env,VCB_PID:'',VCB_SOURCE:root,VCB_EXE:binary};
for(const name of ['CONFIG','COMMANDS','EVENTS','LOG']){
  const file=join(name.toLowerCase());
  fs.writeFileSync(file,name==='CONFIG'?'{}':'',{mode:0o600,flag:'wx'});
  env['VCB_'+name]=file;
}
const driver=join('vcdebug.py');
fs.copyFileSync(path.resolve(__dirname,'../assets/vcdebug.py'),driver);
const child=cp.spawn('/usr/bin/xcrun',['lldb','--no-lldbinit','--batch',
  '-o','settings set target.prefer-dynamic-value no-dynamic-values',
  '-o','settings set frame-format "VC-frame\\n"',
  '-o','settings set thread-format "VC-thread\\n"',
  '-o','command script import '+JSON.stringify(driver),'-o','script vcdebug.run(lldb.debugger)'],
  {env,cwd:root,stdio:['ignore','inherit','inherit']});
let events=0,stops=0,exit=false,problem='',last=0;
const send=cmd=>fs.appendFileSync(env.VCB_COMMANDS,JSON.stringify(cmd)+'\n');
function poll(){
  const rows=fs.readFileSync(env.VCB_EVENTS,'utf8').split('\n');rows.pop();
  while(events<rows.length){
    const e=JSON.parse(rows[events++]);
    if(e.event==='error'){problem=e.text; console.error(problem);send({op:'stop'});}
    if(e.event==='exit'){exit=true;console.log(e.text);}
    if(e.event!=='stop')continue;
    console.log('STOP',e.file,e.line,e.func,e.reason);
    if(e.stopId===last||e.file!=='Probe.mm'||!e.stack||!e.source)problem='missing source or invalid stop';
    last=e.stopId;
    stops++;
    if(stops===1)send({op:'break',file:'Probe.mm',line:3});
    if(stops===2&&e.line!==3)problem='breakpoint not reached';
    send({op:['continue','next','step','out','stop'][stops-1]||'stop'});
  }
}
const timer=setInterval(poll,120);
const deadline=setTimeout(()=>{problem='timed out';send({op:'stop'});},65000);
const force=setTimeout(()=>child.kill(),85000);
child.on('close',(code,signal)=>{
  clearTimeout(deadline);clearTimeout(force);clearInterval(timer);poll();
  try {
    assert.equal(code,0,'LLDB exit: '+code+' '+signal);assert.equal(problem,'');
    assert.equal(stops,5);assert.ok(exit);console.log('Verified LLDB breakpoint, continue, next, step, out and clean exit');
  } finally {
    if(path.dirname(root)===fs.realpathSync(os.tmpdir())&&path.basename(root).startsWith('vcmrb-lldb-'))fs.rmSync(root,{recursive:true,force:true});
  }
});
