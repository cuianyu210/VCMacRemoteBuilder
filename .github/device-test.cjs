const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict');
const base=path.resolve(__dirname,'../assets');
const body=fs.readFileSync(path.join(base,'device.cjs'),'utf8');
const api=new Function('require',body+'\nreturn {dvNormalizeDevices,dvRequest,dvEvaluateSigning,dvRedact,dvFailure};')(require);
const core='aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee',udid='00000000-1111111111111111';
const device={identifier:core,hardwareProperties:{reality:'physical',platform:'iOS',deviceType:'iPhone',udid,marketingName:'iPhone Test'},deviceProperties:{name:'Test phone',osVersionNumber:'26.0',bootState:'booted',developerModeStatus:'enabled',ddiServicesAvailable:true},connectionProperties:{pairingState:'paired',tunnelState:'connected',transportType:'wired'}};
const list=api.dvNormalizeDevices({result:{devices:[device,{...device,identifier:'ffffffff-bbbb-cccc-dddd-eeeeeeeeeeee',hardwareProperties:{...device.hardwareProperties,reality:'simulated'}},{...device,hardwareProperties:{...device.hardwareProperties,platform:'tvOS',deviceType:'AppleTV'}}]}});
assert.equal(list.length,1);assert(list[0].public.available);assert.equal(list[0].public.transport,'USB');
assert(!JSON.stringify(list[0].public).includes(core));assert(!JSON.stringify(list[0].public).includes(udid));
assert.deepEqual(Object.keys(list[0].public).sort(),['id','name','model','os','available','detail','transport'].sort());
const clone=value=>JSON.parse(JSON.stringify(value));
for(const change of [x=>x.connectionProperties.pairingState='unpaired',x=>x.connectionProperties.tunnelState='disconnected',x=>x.deviceProperties.developerModeStatus='disabled',x=>x.deviceProperties.isLocked=true]){
 const row=clone(device);change(row);assert.equal(api.dvNormalizeDevices({result:{devices:[row]}})[0].public.available,false);
}
assert.deepEqual(api.dvNormalizeDevices({result:{devices:[]}}),[]);
const request=api.dvRequest({id:list[0].id,team:'ABCDEFGHIJ',bundle:'com.example.test',launch:false,provision:false});
for(const change of [{id:core},{team:'bad;echo'},{team:0},{bundle:'com.example;touch'},{launch:'yes'},{pid:1}]) assert.throws(()=>api.dvRequest({...request,...change}));
const facts={bundle:'com.example.test',minimumOS:'15.0',families:[1,2],signatureTeam:'ABCDEFGHIJ',entitlements:{'com.apple.developer.team-identifier':'ABCDEFGHIJ','application-identifier':'ABCDEFGHIJ.com.example.test','get-task-allow':true},profileEntitlements:{'application-identifier':'ABCDEFGHIJ.*','get-task-allow':true},profileTeams:['ABCDEFGHIJ'],profilePrefixes:['ABCDEFGHIJ'],profileDevices:[udid],profileExpiry:'2099-01-01T00:00:00Z',profileAllDevices:false,certificateMatched:true};
assert.deepEqual(api.dvEvaluateSigning(facts,request,list[0],0),{bundle:'com.example.test',team:'ABCDEFGHIJ'});
for(const change of [x=>x.minimumOS='99.0',x=>x.families=[2],x=>x.certificateMatched=false,x=>x.profileDevices=[],x=>x.profileAllDevices=true,x=>x.profileExpiry='invalid',x=>x.entitlements['get-task-allow']=false,x=>x.profileEntitlements['get-task-allow']=false,x=>x.profileTeams=['ZZZZZZZZZZ'],x=>x.entitlements['application-identifier']='ABCDEFGHIJ.com.other',x=>x.profileEntitlements['application-identifier']='ABCDEFGHIJ.com.other']){
 const bad=clone(facts);change(bad);assert.throws(()=>api.dvEvaluateSigning(bad,request,list[0],0));
}
assert(!api.dvRedact(core+' '+udid,[core,udid]).includes(udid));
assert(!api.dvFailure('Device '+udid+' is locked','安装').message.includes(udid));
const combined=['build.cjs','target.cjs','apple.cjs','device.cjs','debug.cjs','worker.cjs'].map(name=>fs.readFileSync(path.join(base,name),'utf8')).join('\n');
new Function('require',combined);
console.log('PASS devices: physical iOS filtering, public-only IDs, empty list, unavailable states, request validation, development signing/profile/device/certificate checks, redaction, worker concatenation. No device commands executed.');
