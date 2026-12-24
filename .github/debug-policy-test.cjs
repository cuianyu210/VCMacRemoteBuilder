'use strict';
// Exercise the actual argument block and command loop without Xcode, SSH or a device.
const fs = require('node:fs'), path = require('node:path'), assert = require('node:assert/strict');
const cp = require('node:child_process');
const assets = path.resolve(__dirname, '../assets');
const apple = fs.readFileSync(path.join(assets, 'apple.cjs'), 'utf8');
const start = apple.indexOf("  const common = ['xcodebuild'");
const end = apple.indexOf('  const plist = ', start);
assert(start >= 0 && end > start);
const argsFor = new Function('action', 'kind', `
  const selector=['-project','Fixture.xcodeproj'],scheme='Fixture',profile='Debug',derived='/tmp/derived',jobs=3;
  const session=['preview','debug','logs','siminstall'].includes(action),deploy=action==='deploy';
  const simulator=session&&kind!=='macapp',sim={udid:'fixture',arch:'arm64'},targetArch='arm64',minOS='13.0',iosMin='15.0';
  const physical={udid:'fixture'},physicalRequest={team:'',bundle:'',provision:false};
  const log=()=>{};
  ${apple.slice(start,end)}
  return common;
`);
for (const kind of ['macapp','ioscheck']) {
  const values=argsFor('debug',kind);
  assert.equal(values.filter(v=>v==='ENABLE_DEBUG_DYLIB=NO').length,1);
}
for (const [action,kind] of [['build','macapp'],['build','ios'],['preview','macapp'],['preview','ioscheck'],['logs','macapp'],['logs','ioscheck'],['siminstall','ioscheck'],['deploy','ios']]) {
  assert(!argsFor(action,kind).some(v=>v.startsWith('ENABLE_DEBUG_DYLIB=')),action+':'+kind);
}
const body=fs.readFileSync(path.join(assets,'debug.cjs'),'utf8');
const policy=new Function('require',body+'\nreturn vcRecoverableDebuggerError;')(require);
for(const command of ['break','pause','continue','next','step','out']) {
  for(const state of ['stopped','running']) assert(policy({recoverable:true,command,state}));
}
for(const value of [{},{recoverable:true},{recoverable:true,command:'stop',state:'stopped'},
  {recoverable:true,command:'break',state:'exited'},{recoverable:false,command:'break',state:'stopped'}]) assert(!policy(value));
assert(body.includes('if (!event.recoverable) lastDebuggerError = '));
const events = require('node:events'), os = require('node:os');
const root = fs.mkdtempSync(path.join(os.tmpdir(),'vcmrb-debug-policy-'));
try {
  const commands = path.join(root,'commands');
  fs.writeFileSync(path.join(root,'Good.mm'),'int main() { return 0; }\n');
  fs.writeFileSync(commands,'');
  const input = new events.EventEmitter();
  for(const name of ['setEncoding','pause','resume','unref']) input[name]=()=>{};
  const messages=[];
  const api = new Function('require','process','msg',body+'\nreturn {vcCommands};')(require,{stdin:input},m=>messages.push(m.data));
  let state='stopped',stopped=false;
  const disconnect=api.vcCommands(root,commands,()=>{},()=>{stopped=true;},value=>{if(value)state=value;return state;});
  const send=value=>input.emit('data',JSON.stringify(value)+'\n');
  for(const spec of [{file:'missing.mm',line:1},{file:'../outside.mm',line:1},{file:'Good.mm',line:0}]) {
    send({op:'break',...spec});
    const error=messages.at(-1);
    assert.equal(error.event,'error');assert.equal(error.recoverable,true);assert.equal(error.command,'break');assert.equal(error.state,'stopped');
  }
  assert.equal(fs.readFileSync(commands,'utf8'),'');assert.equal(stopped,false);
  send({op:'break',file:'Good.mm',line:1});
  assert.deepEqual(JSON.parse(fs.readFileSync(commands,'utf8').trim()),{op:'break',file:'Good.mm',line:1});
  send({op:'continue'});assert.equal(state,'running');
  send({op:'break',file:'missing.mm',line:1});assert.equal(messages.at(-1).state,'running');
  disconnect();
  const unwritable=path.join(root,'directory');fs.mkdirSync(unwritable);
  const detach=api.vcCommands(root,unwritable,()=>{},()=>{stopped=true;},()=>state);
  send({op:'pause'});
  assert.equal(stopped,true);assert.notEqual(messages.at(-1).recoverable,true);
  detach();
} finally { fs.rmSync(root,{recursive:true,force:true}); }
const python = String.raw`
import ast,json,sys
from pathlib import Path
source=ast.parse(Path(sys.argv[1]).read_text(encoding='utf8'))
loop=next(n for n in ast.walk(source) if isinstance(n,ast.While) and isinstance(n.test,ast.Compare) and isinstance(n.test.left,ast.Constant) and n.test.left.value==b'\n')
function=ast.FunctionDef(name='dispatch',args=ast.arguments(posonlyargs=[],args=[ast.arg(arg='pending')],kwonlyargs=[],kw_defaults=[],defaults=[]),body=[loop],decorator_list=[])
module=ast.fix_missing_locations(ast.Module(body=[function],type_ignores=[]))
events=[]; calls=[]
class Process:
    state=5
    def GetState(self): return self.state
process=Process()
def authorized():
    if invalid_identity[0]: raise RuntimeError('identity mismatch')
def breakpoint(command):
    if command['file']=='missing.mm': raise FileNotFoundError('missing source')
    calls.append(command['file'])
def emit(event,**fields): events.append(dict(event=event,**fields))
invalid_identity=[False]
scope=dict(json=json,authorized=authorized,process=process,breakpoint=breakpoint,emit=emit,stopped_states=(5,),terminal_states=(0,1,9,10),tail_logs=lambda *_:None)
exec(compile(module,'vcdebug-command-loop','exec'),scope)
pack=lambda items: ''.join(json.dumps(v)+'\n' for v in items).encode()
scope['dispatch'](pack([dict(op='break',file='missing.mm',line=1),dict(op='break',file='good.mm',line=3)]))
assert len(events)==1 and events[0]==dict(event='error',text='missing source',recoverable=True,command='break',state='stopped')
assert calls==['good.mm'] and process.state==5
events.clear();process.state=6
scope['dispatch'](pack([dict(op='break',file='missing.mm',line=1)]))
assert events[0]['state']=='running'
events.clear();invalid_identity[0]=True
try: scope['dispatch'](pack([dict(op='break',file='good.mm',line=1)]))
except RuntimeError as e: assert str(e)=='identity mismatch'
else: raise AssertionError('ownership failure must terminate the session')
assert events==[]
print('PASS command loop: retryable breakpoint failure preserves state; subsequent command accepted; identity mismatch remains fatal')
`;
const interpreter=process.platform==='win32'?'py':'python3';
const argv=(process.platform==='win32'?['-3']:[]).concat(['-B','-c',python,path.join(assets,'vcdebug.py')]);
const result=cp.spawnSync(interpreter,argv,{encoding:'utf8',windowsHide:true});
assert.equal(result.error,undefined,result.error?.message);
assert.equal(result.status,0,result.stdout+'\n'+result.stderr);
process.stdout.write(result.stdout);
console.log('PASS debug policy: invocation-only dylib override for macOS/iOS debugging; recoverable Node events cannot mask fatal session errors');
