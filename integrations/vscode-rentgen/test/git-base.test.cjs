'use strict';
const {test} = require('node:test');
const assert = require('node:assert/strict');
const {createClient,profileConfig} = require('../lib/core.cjs');
const {createGitBase} = require('../lib/git-base.cjs');

const project_id='ef8f4e50-1e3a-4f32-86d4-9d43bf556973';
const git={repository:'C:\\Мой каталог\\project',executable:'C:\\Program Files\\Git\\cmd\\git.exe',sha256:'7'.repeat(64)};
const profile={schema:1,core_version:'0.1.0.dev20',python:'C:\\kit\\python.exe',registry:'C:\\State\\registry.db',
  project_id,workbench_wasm_sha256:'6'.repeat(64),semantic:{module:'C:\\Trusted\\_rentgen_semantic.pyd',
    sha256:'5'.repeat(64),cache:'C:\\Profile\\cache',git_base:git}};
const config=git_base=>({...profile,semantic:{...profile.semantic,git_base}});
const snap=c=>({project_id,snapshot_id:c.repeat(64),manifest_hash:c.repeat(64)});
const base=snap('a'), current=snap('b'), pins={base_commit:'3'.repeat(40),tip_commit:'4'.repeat(40)};

test('Git is opt-in, with a separate profile pin and a WASM correlation export',()=>{
  const plain=structuredClone(profile);
  delete plain.semantic.git_base;
  assert.equal(createGitBase(null,null,{config:plain,rustIndex:{correlateGitBase(){}}}),null);
  assert.equal(createGitBase(null,null,{config:profile,rustIndex:{}}),null);
  assert.deepEqual(profileConfig(profileConfig(profile)).semantic.git_base,git);
  assert.ok(Object.isFrozen(profileConfig(profile).semantic.git_base));
  for (const invalid of [undefined,false,null,{},[],{...git,sha256:'F'.repeat(64)},{...git,other:true},
    {...git,repository:'C:\\Repo\\..\\checkout'},{...git,repository:'\\\\host\\repo'},{...git,repository:'relative'},
    {...git,executable:'git.exe'},{...git,executable:git.executable+':git.exe'},{...git,executable:'C:\\other.exe'}])
    assert.throws(()=>profileConfig(config(invalid)),/INVALID_EDITOR_PROFILE/);
  const unpinned=structuredClone(profile); delete unpinned.workbench_wasm_sha256;
  assert.throws(()=>profileConfig(unpinned),/INVALID_EDITOR_PROFILE/);
});

test('only two typed IDs cross the command boundary, pinned paths are separate argv',async()=>{
  const calls=[];
  const execute=async(exe,args)=>{
    assert.equal(exe,profile.python); calls.push(args);
    return {code:0,stdout:Buffer.from('{"result":{"git_base":{"schema":1}}}')};
  };
  const client=createClient(profile,{execute});
  for (const bad of [null,{},[],{...pins,base_commit:'--help'},{...pins,tip_commit:'HEAD'},
    {...pins,tip_commit:'A'.repeat(40)},{...pins,tip_commit:'f'.repeat(64)},{...pins,tip_commit:pins.base_commit},
    {...pins,repository:'C:\\other'},{...pins,executable:git.executable},{...pins,tip_commit:[pins.tip_commit]}])
    await assert.rejects(client.gitBase(base,current,bad),/GIT_BASE_INVALID/);
  await assert.rejects(client.gitBase(current,current,pins),/GIT_BASE_SAME/);
  await assert.rejects(client.gitBase({...base,project_id:'other'},current,pins),/PROJECT_MISMATCH/);
  const plain=structuredClone(profile);
  delete plain.semantic.git_base;
  await assert.rejects(createClient(plain,{execute}).gitBase(base,current,pins),/GIT_BASE_UNAVAILABLE/);
  assert.equal(calls.length,0);
  assert.ok(Object.isFrozen(await client.gitBase(base,current,pins)));
  assert.deepEqual(calls,[['-I','-m','rentgen_core','snapshot-git-base','--registry',profile.registry,'--project',project_id,
    '--base-snapshot',base.snapshot_id,'--snapshot',current.snapshot_id,'--base-commit',pins.base_commit,'--tip-commit',pins.tip_commit,
    '--repository',git.repository,'--git-executable',git.executable,'--git-sha256',git.sha256,
    '--semantic-module',profile.semantic.module,'--semantic-sha256',profile.semantic.sha256]]);
  client.dispose();
  await assert.rejects(client.gitBase(base,current,pins),/TRUST_REQUIRED/);
  assert.equal(calls.length,1);
});

const filePins={...pins,current_commit:'5'.repeat(40),base_snapshot:base.snapshot_id};
const local=snap('d');
const head={project_id,revision:4,source_revision:1,snapshot:current};
const token='8'.repeat(64)+':128';
const choice={path:'База/$(folder)/Forms/Item/Module.bsl',plan_id:'7'.repeat(64)};

test('one checked page selection is a path and plan ID, never extra Git arguments',async()=>{
  const calls=[];
  let proof;
  const client=createClient(profile,{execute:async(exe,args)=>{
    calls.push(args);
    return {code:0,stdout:Buffer.from(JSON.stringify({result:{git_base:{schema:3},module_review:proof}}))};
  }});
  for (const bad of [null,{},{...choice,write:true},{...choice,path:'/Bad.bsl'},
      {...choice,plan_id:'HEAD'},{...choice,path:'../A.bsl'},{...choice,path:'Bad.xml'},
      {...choice,path:'\0.bsl'},{...choice,path:'я'.repeat(2048)+'.bsl'},
      {...choice,descriptor:true},{...choice,path:'a.xml',descriptor:false},{...choice,path:'a.mdo',descriptor:null},
      {...choice,path:'a.xml',descriptor:true,follow_moves:true},{...choice,path:'a.mdo',descriptor:1},
      {...choice,current_layer:'addon'},{...choice,follow_moves:true,upstream_layer:'invalid/name'},
      ...['',null,false,'Я','abc\n','a'.repeat(65),undefined].map(current_layer=>({...choice,current_layer,follow_moves:true})),
      {...choice,follow_moves:false},{...choice,follow_moves:1},{...choice,follow_moves:null}])
    await assert.rejects(client.gitFiles(local,current,filePins,token,bad),/GIT_PLAN_SELECTION_MISMATCH/);
  assert.equal(calls.length,0);
  await assert.rejects(client.gitFiles(local,current,filePins,token,choice),/GIT_BASE_MISMATCH/);
  proof={review_id:'6'.repeat(64)};
  const selected=await client.gitFiles(local,current,filePins,token,choice);
  assert.deepEqual(selected.module_review,proof);
  const args=calls.at(-1);
  assert.equal(args.filter(x=>x==='--plan-module='+choice.path).length,1);
  assert.equal(args[args.indexOf('--expect-plan-id')+1],choice.plan_id);
  assert.equal(args[args.indexOf('--plan-cursor')+1],token);
  await client.gitFiles(local,current,filePins,token,{...choice,follow_moves:true});
  assert.equal(calls.at(-1).filter(v=>v==='--follow-plan-module='+choice.path).length,1);
  assert.equal(calls.at(-1).some(v=>v.startsWith('--plan-module=')),false);
  await client.gitFiles(local,current,filePins,token,{...choice,follow_moves:true,current_layer:'own_1',upstream_layer:'incoming-2'});
  assert.deepEqual(calls.at(-1).filter(v=>v.includes('module-layer')),[
    '--current-module-layer=own_1','--upstream-module-layer=incoming-2']);
  for (const path of ['Documents/Order.xml','Documents/Order/Order.mdo']){
    await client.gitFiles(local,current,filePins,token,{...choice,path,descriptor:true});
    assert.deepEqual(calls.at(-1).filter(v=>v.startsWith('--plan-')),['--plan-cursor','--plan-descriptor='+path]);
  }
  await assert.rejects(client.gitFiles(local,current,filePins,token),/GIT_BASE_MISMATCH/);
});

test('file plans send three pins and a checked continuation without accepting extra command options',async()=>{
  const calls=[];
  const client=createClient(profile,{execute:async(exe,args)=>{
    calls.push(args);
    return {code:0,stdout:Buffer.from('{"result":{"git_base":{"schema":3}}}')};
  }});
  for(const bad of [null,{}, {...filePins,base_snapshot:'HEAD'}, {...filePins,current_commit:filePins.base_commit},
    {...filePins,current_commit:pins.tip_commit},{...filePins,current_commit:'a'.repeat(64)},
    {...filePins,current_commit:'--help'}, {...filePins,git_executable:'git'}, {...filePins,draft_id:'x'}])
    await assert.rejects(client.gitFiles(local,current,bad),/GIT_BASE_INVALID/);
  for(const bad of ['','--help','e'.repeat(64)+':01',token+' ',null,42])
    await assert.rejects(client.gitFiles(local,current,filePins,bad),/GIT_PLAN_CURSOR_INVALID/);
  assert.equal(calls.length,0);
  assert.equal((await client.gitFiles(local,current,filePins,token)).schema,3);
  const args=calls[0];
  assert.equal(args[3],'snapshot-git-base');
  for(const [option,value] of Object.entries({...filePins,current_snapshot:local.snapshot_id,
    snapshot:current.snapshot_id,plan_cursor:token,repository:git.repository,git_executable:git.executable,
    git_sha256:git.sha256,semantic_module:profile.semantic.module,semantic_sha256:profile.semantic.sha256})) {
    const key='--'+option.replaceAll('_','-');
    assert.equal(args.filter(v=>v===key).length,1,key);
    assert.equal(args[args.indexOf(key)+1],value);
  }
  assert.ok(!args.includes('--draft-commit'));
  client.dispose();
});

function fileUi(options={}) {
  const selectedChoice=options.descriptor?{...choice,path:options.descriptor,descriptor:true}:choice;
  let generation=1,seq=0;
  const calls=[],prompts=[],pages=[],errors=[],details=[],commands={},context={subscriptions:[]};
  const answers=[filePins.base_snapshot,pins.base_commit,filePins.current_commit,pins.tip_commit];
  const root={workspace:{isTrusted:true},commands:{registerCommand(id,fn){commands[id]=fn;return {dispose(){}};}},
    window:{
      showInputBox(request){prompts.push(request.prompt);return options.cancel===prompts.length ? undefined : answers.shift();},
      showQuickPick(items,opts){
        pages.push([items,opts]);
        if(options.switch) generation++;
        if(options.untrusted) root.workspace.isTrusted=false;
        if (options.targets && pages.length>2) {
          assert.deepEqual(items.map(r=>r.label),['base','addon','partner']);
          if (options.targetCancel) return;
          if (options.targetSwitch) generation++;
          if (options.targetClone) return {...items[1]};
          const role=pages.length===3?'current_layer':'upstream_layer';
          return items.find(i=>i.label===(options.targets[role]||'base'));
        }
        if (options.multiple && pages.length===3) {
          if (options.switchLink) generation++;
          if (options.cancelLink) return;
          return options.cloneLink?{...items[1]}:items[1];
        }
        if (options.inspect && pages.length===2) return options.clone?{...items[0]}:items[0];
        return pages.length===1?items.at(-1):undefined;
      },
      showErrorMessage(text){errors.push(text);},
      showInformationMessage(...args){
        details.push(args);
        if (options.switchOnFollow) generation++;
        if (options.follow) return options.targets?args[3]:args[2];
      },
    }};
  const views={selectedSnapshot:()=>local,contextVersion:()=>generation};
  const rustIndex={correlateGitBase(){throw Error('WRONG_PROOF');}};
  if(!options.legacy)rustIndex.correlateGitFiles=(r,report)=>{
    assert.equal(r.current_commit,filePins.current_commit);
    assert.equal(r.current_snapshot,local.snapshot_id);
    assert.equal(r.selection.project_id,project_id);
    assert.equal(r.selection.base_snapshot,base.snapshot_id);
    assert.equal(r.selection.snapshot,current.snapshot_id);
    assert.deepEqual(r.selection.head,head);
    assert.equal(r.selection.git_sha256,git.sha256);
    if (r.module) {
      assert.equal(r.cursor,token);
      const moved=Boolean(options.directFollow || (options.follow && calls.length===4));
      assert.deepEqual(r.module,moved?{...choice,follow_moves:true,...options.targets}:selectedChoice);
      assert.deepEqual(report,{git_base:{cursor:token},module_review:{write_allowed:false}});
      if (options.multiple) return {module_review:report.module_review,module_display:{
        message:"Два модуля",detail:"Объект и форма",
        modules:[{label:'first',body:'A'},{label:'second',body:'B'}]}};
      if (options.absent)
        return {module_review:{...report.module_review,state:moved?'path_changed':'presence_changed',
          base:options.added?null:{identity:{path:'base/Forms/Item/Module.bsl'}},current:null,upstream:null},module_display:{message:moved?'Перемещение':'Нет пути',detail:'Сверено'}};
      return {module_review:report.module_review,module_display:{message:'Проверено',detail:'Владелец · Document.Order'}};
    }
    assert.equal(r.cursor,report.cursor);
    if(options.corrupt) throw Error('GIT_BASE_MISMATCH');
    return {title:'Checked page',plan_id:choice.plan_id,items:[{label:'module.bsl'}],
      next_cursor:report.cursor?null:token,write_allowed:false};
  };
  let summaryCalls=0;
  const client={async head(){seq++;return (seq===2 && options.moved || seq===4 && options.late || seq===5 && options.lateLink)?{...head,revision:5}:head;},
    async metadataSummary(snap){
      assert.deepEqual(snap,options.noOtherLayer?([local,current][summaryCalls++]):pages.length===2?local:current);
      if (options.noOtherLayer) return {snapshot:snap,layers:[{layer_id:'base',status:'supported'}]};
      return {snapshot:snap,layers:['base','addon','partner'].map(layer_id=>({layer_id,status:'supported'}))};
    },
    async gitFiles(selected,incoming,chosen,cursor,module){
      assert.deepEqual(selected,local);assert.deepEqual(incoming,current);
      assert.deepEqual(chosen,filePins);
      calls.push(cursor);
      if (module) {
        if (options.gone) generation++;
        if (options.limit) throw Error('GIT_DESCRIPTOR_LIMIT');
        assert.deepEqual(module,options.directFollow || (options.follow && calls.length===4)?
          {...choice,follow_moves:true,...options.targets}:selectedChoice);
        return {git_base:{cursor},module_review:{write_allowed:false}};
      }
      return {cursor,plan:{items:[{path:selectedChoice.path}]}};
    }};
  const ui={calls,prompts,pages,errors,details};
  if (options.returnable) {
    const mark={index:0,stamp:'b'.repeat(64)};
    const doc={isDirty:true,version:9,isClosed:false};
    root.window.activeTextEditor={document:doc};
    root.window.createQuickPick=()=>({
      onDidAccept(fn){this.accept=fn;},onDidHide(fn){this.hide=fn;},onDidChangeActive(fn){this.change=fn;},
      show(){
        ui.showing=this;
        assert.equal(this.activeItems[0],this.items[0]);
        assert.equal(this.title,'Checked page');
        if(options.edit) doc.version++;
        if(options.switchEditor) root.window.activeTextEditor=undefined;
        if(options.accept) this.accept();
        else if(!options.hold) this.hide();
      },
      dispose(){ui.disposed=true;},
    });
    rustIndex.navigateGitFiles=(query,observed,back)=>{
      const correlation=rustIndex.correlateGitFiles(query,observed);
      if(query.module) {assert.equal(back,undefined);return {correlation,token:mark};}
      assert.deepEqual(back,mark);
      if(options.refused) throw Error('GIT_PLAN_SELECTION_MISMATCH');
      return {correlation,index:mark.index};
    };
    ui.switch=()=>{generation++;};
    ui.dispose=()=>context.subscriptions.forEach(s=>s.dispose());
  }
  createGitBase(root,context,{views,config:profile,rustIndex,client});
  return Object.assign(ui,{run:commands['rentgen.reviewGitPlan'],back:commands['rentgen.returnToGitPlan']});
}

test('return restores a checked second page without repeating input, including after Escape',async()=>{
  assert.equal(fileUi({}).back,undefined);
  const ui=fileUi({returnable:true,inspect:true});
  await assert.rejects(ui.back(),/GIT_PLAN_RETURN_EMPTY/);
  await ui.run();
  for(let attempt=0;attempt<2;attempt++)
    assert.deepEqual(await ui.back({cursor:'forged'}),{cancelled:true,index:0,plan_id:choice.plan_id});
  assert.equal(ui.prompts.length,4);
  assert.deepEqual(ui.calls,[undefined,token,token,token,token]);
  assert.equal(ui.disposed,true);
  ui.switch();
  await assert.rejects(ui.back(),/HEAD_CONFLICT/);
  assert.equal(ui.calls.length,5);
});

test('return rechecks the module on Enter and rejects a stale page, edit or focus',async()=>{
  const ui=fileUi({returnable:true,accept:true,inspect:true});
  await ui.run();
  await ui.back();
  assert.equal(ui.details.length,2);
  assert.deepEqual(ui.calls,[undefined,token,token,token,token]);
  for (const key of ['refused','edit','switchEditor']) {
    const changed=fileUi({returnable:true,inspect:true,[key]:true});
    await changed.run();
    await assert.rejects(changed.back(),key==='refused'?/GIT_PLAN_SELECTION_MISMATCH/:/HEAD_CONFLICT/);
    assert.equal(Boolean(changed.showing),key!=='refused');
    assert.equal(changed.details.length,1);
  }
});

test('return disposes its picker on shutdown and refuses a concurrent command',async()=>{
  const ui=fileUi({returnable:true,inspect:true,hold:true});
  await ui.run();
  const pending=ui.back();
  await new Promise(resolve=>setImmediate(resolve));
  assert.ok(ui.showing);
  await assert.rejects(ui.back(),/GIT_BASE_BUSY/);
  ui.dispose();
  await assert.rejects(pending,/TRUST_REQUIRED/);
  assert.equal(ui.disposed,true);
});

test('a pick rechecks the same page, raw module and plan before displaying retained object IDs', async()=>{
  const ui=fileUi({inspect:true});
  await ui.run();
  assert.deepEqual(ui.calls,[undefined,token,token]);
  assert.deepEqual(ui.details,[['Проверено',{modal:true,detail:'Владелец · Document.Order'}]]);
  for (const kind of ['gone','late','clone']) {
    const invalid=fileUi({inspect:true,[kind]:true});
    await assert.rejects(invalid.run(),kind==='clone'?/GIT_PLAN_SELECTION_MISMATCH/:/HEAD_CONFLICT/);
    assert.deepEqual(invalid.details,[]);
    assert.equal(invalid.calls.length,kind==='clone'?2:3);
  }
  const direct=fileUi();
  const page=await direct.run(filePins,{...choice,cursor:token});
  assert.equal(page.correlation.module_review.write_allowed,false);
  assert.deepEqual(direct.calls,[token]);
  assert.equal(direct.details.length,0);
  await assert.rejects(direct.run(filePins,{...choice,repo:'/other'}),/GIT_PLAN_SELECTION_MISMATCH/);
  assert.equal(direct.calls.length,1);
});

test('pick a descriptor by the verified path even if its displayed label resembles BSL',async()=>{
  for (const path of ['Documents/Order.xml','Documents/Order/Order.mdo']) {
    const ui=fileUi({inspect:true,descriptor:path});
    await ui.run();
    assert.deepEqual(ui.calls,[undefined,token,token]);
    assert.equal(ui.details.length,1);
    const direct=fileUi({descriptor:path});
    const options={...choice,path,descriptor:true,cursor:token};
    const result=await direct.run(filePins,options);
    assert.equal(result.correlation.module_review.write_allowed,false);
    assert.deepEqual(direct.calls,[token]);
    for (const extra of [{follow_moves:true},{descriptor:false},{descriptor:1},{descriptor:null}]){
      await assert.rejects(direct.run(filePins,{...options,...extra}),/GIT_PLAN_SELECTION_MISMATCH/);
    }
    assert.deepEqual(direct.calls,[token]);
    const changed=fileUi({inspect:true,descriptor:path,gone:true});
    await assert.rejects(changed.run(),/HEAD_CONFLICT/);
    assert.deepEqual(changed.details,[]);
  }
});

test('too many linked modules never displays a partial selection or a stale-page error',async()=>{
  const ui=fileUi({inspect:true,descriptor:'Documents/Order.xml',limit:true});
  await assert.rejects(ui.run(),/GIT_DESCRIPTOR_LIMIT/);
  assert.equal(ui.errors.length,1);
  assert.match(ui.errors[0],/32/);
  assert.equal(ui.pages.length,2);
  assert.deepEqual(ui.details,[]);
});

test('a descriptor with more than one module keeps the verified choice and rechecks context',async()=>{
  const args={inspect:true,descriptor:'Documents/Order.xml',multiple:true};
  const ui=fileUi(args);
  await ui.run();
  assert.equal(ui.pages[2][1].title,'Два модуля');
  assert.deepEqual(ui.details,[['Два модуля',{modal:true,detail:'B'}]]);
  for(const key of ['switchLink','cloneLink','lateLink']){
    const stale=fileUi({...args,[key]:true});
    await assert.rejects(stale.run(),key==='cloneLink'?/GIT_PLAN_SELECTION_MISMATCH/:/HEAD_CONFLICT/);
    assert.deepEqual(stale.details,[]);
  }
  const cancelled=fileUi({...args,cancelLink:true});
  await cancelled.run();
  assert.deepEqual(cancelled.details,[]);
});

test('follow an ancestor only after a confirmed missing path and repeat the same verified selection',async()=>{
  const missing={absent:true,inspect:true};
  const ui=fileUi({...missing,follow:true});
  await ui.run();
  assert.deepEqual(ui.calls,[undefined,token,token,token]);
  assert.deepEqual(ui.details,[['Нет пути',{modal:true,detail:'Сверено'},'Найти по UUID','Сравнить другой слой'],
    ['Перемещение',{modal:true,detail:'Сверено'}]]);
  for(const extra of [{},{added:true,follow:true}]){
    const cancelled=fileUi({...missing,...extra});
    await cancelled.run();
    assert.equal(cancelled.calls.length,3);
    assert.equal(cancelled.details[0].length,extra.added?2:4);
  }
  const stale=fileUi({...missing,follow:true,switchOnFollow:true});
  await assert.rejects(stale.run(),/HEAD_CONFLICT/);
  assert.equal(stale.calls.length,3);
  const direct=fileUi({...missing,directFollow:true});
  const page=await direct.run(filePins,{...choice,cursor:token,follow_moves:true});
  assert.equal(page.correlation.module_review.state,'path_changed');
  assert.equal(direct.details.length,0);
  for(const invalid of [false,1,'yes',null])
    await assert.rejects(direct.run(filePins,{...choice,cursor:token,follow_moves:invalid}),/GIT_PLAN_SELECTION_MISMATCH/);
  assert.equal(direct.calls.length,1);
});

test('the active snapshot is the local side, while project HEAD supplies incoming changes',async()=>{
  const f=fileUi();
  await f.run();
  assert.equal(f.prompts.length,4);
  assert.deepEqual(f.calls,[undefined,token]);
  assert.equal(f.pages.length,2);
  assert.equal(f.pages[0][0][0].label,'module.bsl');
  assert.equal(f.pages[1][0].length,1);
  assert.equal(f.pages[0][1].title,'Checked page');
  const command=fileUi();
  const page=await command.run(filePins);
  assert.equal(page.correlation.write_allowed,false);
  assert.equal(command.prompts.length+command.pages.length,0);
  assert.equal(fileUi({legacy:true}).run,undefined);
});

test('no stale or cancelled three-snapshot request can show another page',async()=>{
  for (let i=1;i<=4;i++) {
    const f=fileUi({cancel:i});
    assert.equal(await f.run(),undefined);
    assert.equal(f.calls.length+f.errors.length,0);
  }
  for(const [kind,code] of [['moved',/HEAD_CONFLICT/],['corrupt',/GIT_BASE_MISMATCH/],
    ['switch',/HEAD_CONFLICT/],['untrusted',/TRUST_REQUIRED/]]) {
    const f=fileUi({[kind]:true});
    await assert.rejects(f.run(),code);
    assert.deepEqual(f.calls,[undefined]);
    assert.equal(f.pages.length,['switch','untrusted'].includes(kind)?1:0);
    assert.equal(f.errors.length,1);
  }
});

test('a layer comparison repeats the pinned row after explicit picks on the two missing sides',async()=>{
  for (const targets of [{current_layer:'addon',upstream_layer:'partner'},{upstream_layer:'addon'}]) {
    const options={inspect:true,absent:true,follow:true,targets};
    const ui=fileUi(options);
    await ui.run();
    assert.deepEqual(ui.calls,[undefined,token,token,token]);
    assert.equal(ui.pages.length,4);
    assert.equal(ui.details.length,2);
    const explicit=fileUi({directFollow:true,targets,absent:true});
    await explicit.run(filePins,{...choice,cursor:token,follow_moves:true,...targets});
    assert.deepEqual(explicit.calls,[token]);
    assert.equal(explicit.pages.length,0);
    for(const invalid of [{...targets},{...targets,follow_moves:false},
          {follow_moves:true,current_layer:null},{follow_moves:true,current_layer:'addon/path'}])
      await assert.rejects(explicit.run(filePins,{...choice,cursor:token,...invalid}),/GIT_PLAN_SELECTION_MISMATCH/);
    assert.deepEqual(explicit.calls,[token]);
  }
});

test('a cancelled, copied or stale layer choice does not start a lookup',async()=>{
  for(const kind of ['targetCancel','targetSwitch','targetClone']){
    const ui=fileUi({inspect:true,absent:true,follow:true,targets:{current_layer:'addon'},[kind]:true});
    if (kind==='targetCancel') await ui.run();
    else await assert.rejects(ui.run(),kind==='targetSwitch'?/HEAD_CONFLICT/:/GIT_PLAN_SELECTION_MISMATCH/);
    assert.equal(ui.calls.length,3);
    assert.equal(ui.details.length,1);
  }
});

test('keeping both original layers follows the checked row without a target override',async()=>{
  const ui=fileUi({inspect:true,absent:true,follow:true,targets:{}});
  await ui.run();
  assert.deepEqual(ui.calls,[undefined,token,token,token]);
  assert.equal(ui.pages.length,4);
  assert.equal(ui.details.length,2);
  const single=fileUi({inspect:true,absent:true,follow:true,targets:{},noOtherLayer:true});
  await assert.rejects(single.run(),/GIT_LAYER_TARGET_UNAVAILABLE/);
  assert.equal(single.calls.length,3);
  assert.equal(single.pages.length,2);
});
