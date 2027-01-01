'use strict';
// Constructed TreeView surface; no claim of an actual editor run.
const test=require('node:test'),assert=require('node:assert/strict');
const {createMetadataView}=require('../lib/metadata-view.cjs');
const project='00000000-0000-4000-8000-000000000001';
const snapshot=char=>({project_id:project,snapshot_id:char.repeat(64),manifest_hash:char.repeat(64)});
const ref=(selected,path)=>({snapshot:selected,layer_id:'base',relative_path:path,raw_sha256:'b'.repeat(64)});
function deferred(){let resolve;const promise=new Promise(done=>{resolve=done;});return {promise,resolve};}

test('metadata pages disclose partial layers and invalidate old page controls on navigation and snapshot change',async()=>{
  const f=fixture(),seen=[];
  const panel=f.panels.get('rentgen.metadata'), move=f.commands.get('rentgen.metadataPage');
  f.client.metadataSearch=async(selected,{query,offset})=>{
    seen.push([query,offset]);
    return {objects:[{type:'Document',name:'Doc',source_ref:ref(selected,'Documents/Doc.xml')}],
      index:{scanned:0,reused:2,partial:['extension'],duplicateOwners:1},
      returned:1,total_matches:2,next_offset:offset?null:1,completeness:'partial'};
  };
  const [group,next]=await f.metadata.search('Doc');
  assert.match(panel.message,/1–1 из 2.*мс.*использовано 2.*неполный.*extension.*UUID/);
  assert.equal(f.metadata.indexStats().reused,2);
  const item=panel.treeDataProvider.getTreeItem(next);
  assert.equal(item.command.command,'rentgen.metadataPage');
  assert.deepEqual(item.accessibilityInformation,{label:'Следующая страница'});
  await assert.rejects(move(group.token),/UNKNOWN_VIEW_HANDLE/);
  const [prev]=await move(...item.command.arguments);
  assert.match(panel.message,/2–2 из 2/);
  await assert.rejects(move(next.token),/UNKNOWN_VIEW_HANDLE/);
  const [,again]=await move(prev.token);
  assert.deepEqual(seen,[['Doc',0],['Doc',1],['Doc',0]]);
  f.select(snapshot('b'));
  await assert.rejects(move(again.token),/UNKNOWN_VIEW_HANDLE/);
  assert.equal(f.metadata.indexStats(),null);
  f.dispose();
});
function fixture(options={}){
 const commands=new Map(),panels=new Map(),minted=new Map(),requests=[],events=[],opened=[],context={subscriptions:[]};
 let selected=snapshot('a'),trusted=true,counter=0;
 class EventEmitter{constructor(){this.listeners=new Set();this.event=fn=>{this.listeners.add(fn);return {dispose:()=>this.listeners.delete(fn)};};}fire(){for(const fn of this.listeners)fn();}dispose(){}}
 const changed=new EventEmitter();
 const views={selectedSnapshot:()=>selected,onDidChangeContext:changed.event,
  registerSource:(reference,handler)=>{assert.deepEqual(reference.snapshot,selected);const node={kind:'source',ref:reference,handler,token:'source-'+(++counter)};minted.set(node.token,node.ref);return node;},
  selectedSource:token=>{if(!minted.has(token))throw new Error('UNKNOWN_VIEW_HANDLE');return minted.get(token);}};
 const client={metadataSearch:async(s,{query})=>{
  requests.push(['search',s,query]);return {snapshot:s,objects:[{type:'Catalog',name:'Одинаковое имя',source_ref:ref(s,'Catalogs/Первый.xml')},
   {type:'Document',name:'Одинаковое имя',source_ref:ref(s,'Documents/Первый.xml')}],returned:2,total_matches:2,truncated:false,completeness:'supported_layer_inventory'};
 },metadataObject:async(s,reference)=>{
  requests.push(['object',s,reference]);return {object:{modules:{items:[{source_ref:ref(s,reference.relative_path.replace('.xml','/Ext/Module.bsl'))}],truncated:false,total:1}}};
 }};
 const vscode={EventEmitter,TreeItemCollapsibleState:{Collapsed:1,None:0},TreeItem:class{constructor(label,state){this.label=label;this.collapsibleState=state;}},ThemeIcon:class{},
  commands:{registerCommand:(name,fn)=>{commands.set(name,fn);return {dispose(){}};},
   executeCommand:async(name,token)=>{opened.push([name,token]);return views.selectedSource(token);}},
  window:{createTreeView:(id,value)=>{const panel={...value,dispose(){}};panels.set(id,panel);return panel;},showErrorMessage:message=>events.push(message),showInputBox:async()=>undefined}};
 const metadata=createMetadataView(vscode,client,views,context,{...options,trusted:()=>trusted});
 return {metadata,commands,panels,client,requests,minted,events,window:vscode.window,opened,
  select:value=>{selected=value;minted.clear();changed.fire();},trust:value=>{trusted=value;},
  dispose:()=>context.subscriptions.slice().reverse().forEach(item=>item.dispose())};
}
test('a secondary language match is visible alongside the primary synonym',async()=>{
  const f=fixture();
  f.client.metadataSearch=async s=>({objects:[{name:'Doc',type:'Document',synonym:'Документ',
    matched_field:{name:'DueDate',synonym:'Срок поставки'},matched_synonym:'Delivery date',
    source_ref:ref(s,'Documents/Doc.xml')}],returned:1,total_matches:1,completeness:'supported_layer_inventory'});
  const [group]=await f.metadata.search('Delivery');
  const [node]=await f.metadata.children(group.token);
  const provider=f.panels.get('rentgen.metadata').treeDataProvider;
  assert.match(provider.getTreeItem(node).description,/Срок поставки.*Delivery date/);
  f.dispose();
});
test('real object grouping leads to exact module source handles, never equal display labels',async()=>{
 const f=fixture(),groups=await f.metadata.roots();assert.deepEqual(groups.map(g=>g.type),['Catalog','Document']);
 const object=(await f.metadata.children(groups[0].token))[0];
 assert.equal(object.object.name,'Одинаковое имя');
 const modules=await f.metadata.children(object.token);assert.equal(modules[0].ref.relative_path,'Catalogs/Первый/Ext/Module.bsl');
 const provider=f.panels.get('rentgen.metadata').treeDataProvider;
 const item=provider.getTreeItem(modules[0]);assert.equal(item.contextValue,'rentgen.source');
 assert.deepEqual(item.command,{command:'rentgen.openSelection',title:'Открыть сохранённый модуль',arguments:[modules[0].token]});
 assert.equal(item.accessibilityInformation.label,'Module.bsl, base, Catalogs/Первый/Ext/Module.bsl');
 assert.equal(provider.getTreeItem(object).accessibilityInformation.label,'Одинаковое имя, Catalog, base, Catalogs/Первый.xml');
 assert.equal(provider.getTreeItem(groups[0]).accessibilityInformation.label,'Catalog, Объектов 1');
 await assert.rejects(f.metadata.children(object.object.name),/UNKNOWN_VIEW_HANDLE/);
 assert.equal(f.requests.filter(r=>r[0]==='object').length,1);
});
test('same group expansion reuses bounded object handles while module reads reauthorize',async()=>{
 const f=fixture(),group=(await f.metadata.roots())[0];
 const first=await f.metadata.children(group.token),again=await f.metadata.children(group.token);assert.equal(first,again);
 await f.metadata.children(first[0].token);await f.metadata.children(first[0].token);
 assert.equal(f.requests.filter(r=>r[0]==='object').length,2);
});
test('search is bounded and literal, and partial matches are explicitly visible',async()=>{
 const f=fixture();f.client.metadataSearch=async(s,{query})=>{
  assert.equal(query,'--help');return {snapshot:s,objects:[],returned:0,total_matches:500,truncated:true,completeness:'unsupported_layers'};
 };
 assert.deepEqual(await f.commands.get('rentgen.searchMetadata')('--help'),[]);
 assert.match(f.panels.get('rentgen.metadata').message,/неполный/);
 for(const query of ['\n','x'.repeat(257),{},null])await assert.rejects(f.metadata.search(query),/INVALID_SEARCH/);
});
test('disabled legacy Core never receives a new metadata command',async()=>{
 const f=fixture({enabled:false});assert.deepEqual(await f.metadata.roots(),[]);assert.deepEqual(f.requests,[]);
 assert.match(f.panels.get('rentgen.metadata').message,/не предоставляет/);
});
test('new snapshot invalidates previous object handles and late search results',async()=>{
 const f=fixture(),old=(await f.metadata.roots())[0],waiting=deferred(),began=deferred();
 f.client.metadataSearch=async()=>{began.resolve();return waiting.promise;};
 const pending=f.metadata.refresh();await began.promise;f.select(snapshot('b'));
 waiting.resolve({objects:[{type:'Catalog',name:'Old',source_ref:ref(snapshot('a'),'Catalogs/Old.xml')}],returned:1,total_matches:1,truncated:false,completeness:'supported_layer_inventory'});
 assert.deepEqual(await pending,[]);await assert.rejects(f.metadata.children(old.token),/UNKNOWN_VIEW_HANDLE/);
 assert.equal(f.minted.size,0);
});
test('late object expansion cannot register a module under a newer snapshot',async()=>{
 const f=fixture(),group=(await f.metadata.roots())[0],object=(await f.metadata.children(group.token))[0],waiting=deferred(),began=deferred();
 f.client.metadataObject=async()=>{began.resolve();return waiting.promise;};
 const pending=f.metadata.children(object.token);await began.promise;f.select(snapshot('b'));
 waiting.resolve({object:{modules:{items:[{source_ref:ref(snapshot('a'),'secret.bsl')}],truncated:false,total:1}}});
 assert.deepEqual(await pending,[]);assert.equal(f.minted.size,0);
});
test('Core denial clears handles and does not start an automatic retry loop',async()=>{
 const f=fixture(),group=(await f.metadata.roots())[0],object=(await f.metadata.children(group.token))[0];
 const provider=f.panels.get('rentgen.metadata').treeDataProvider;let notifications=0;
 provider.onDidChangeTreeData(()=>notifications++);
 f.client.metadataObject=async()=>{throw new Error('PROJECT_FORBIDDEN');};
 await assert.rejects(f.metadata.children(object.token),/PROJECT_FORBIDDEN/);assert.match(f.panels.get('rentgen.metadata').message,/PROJECT_FORBIDDEN/);
 await assert.rejects(f.metadata.children(object.token),/UNKNOWN_VIEW_HANDLE/);assert.deepEqual(await f.metadata.roots(),[]);
 assert.equal(f.requests.filter(r=>r[0]==='search').length,1);
 assert.equal(notifications,1);assert.deepEqual(await provider.getChildren(),[]);
 assert.throws(()=>provider.getTreeItem(object),/UNKNOWN_VIEW_HANDLE/);
});
test('trust loss or disposal during a request prevents publishing metadata rows',async()=>{
 for(const action of ['trust','dispose']){
  const f=fixture(),waiting=deferred();f.client.metadataSearch=()=>waiting.promise;
  const pending=f.metadata.roots();await new Promise(done=>setImmediate(done));
  if(action==='trust')f.trust(false);else f.dispose();
  waiting.resolve({objects:[],returned:0,total_matches:0,truncated:false,completeness:'supported_layer_inventory'});
  await assert.rejects(pending,/TRUST_REQUIRED/);assert.equal(f.minted.size,0);
 }
});

test('form events link only to their own module and layer, with one entry per handler', async () => {
 const f=fixture(), group=(await f.metadata.roots())[0], object=(await f.metadata.children(group.token))[0];
 const path='Catalogs/Первый/Forms/Item/Ext/Form';
 const file=ref(snapshot('a'),path+'.xml'), module=ref(snapshot('a'),path+'/Module.bsl');
 f.client.metadataObject=async()=>({object:{modules:{items:[{source_ref:module}],truncated:false},
   form_documents:{items:[{source_ref:file,events:{items:['Probe','Probe']}},
    {source_ref:{...file,layer_id:'addon'},events:{items:['Wrong']}}]}}});
 const children=await f.metadata.children(object.token);
 assert.equal(children.length,2);
 assert.equal(children[1].handler,'Probe');
 assert.deepEqual(children[1].ref,module);
 const item=f.panels.get('rentgen.metadata').treeDataProvider.getTreeItem(children[1]);
 assert.match(item.label,/Probe/);
 assert.equal(item.accessibilityInformation.label,'Событие → Probe, base, '+module.relative_path);
});

test('EDT handlers are read lazily with new authorization and stay in their own snapshot',async()=>{
 const s=snapshot('a'), objectRef=ref(s,'Catalogs/Items/Items.mdo');
 const form=ref(s,'Catalogs/Items/Forms/Item/Form.form'),module=ref(s,'Catalogs/Items/Forms/Item/Module.bsl');
 const handle=Object.freeze({});
 let reads=0,parses=0;
 const f=fixture({rustIndex:{edtHandlers(owner,file,target,transfer){
   assert.deepEqual([owner,file,target],[objectRef,form,module]);assert.equal(transfer,handle);
   parses++;return {events:['WhenChanged'],truncated:false};
 }}});
 f.client.metadataSearch=async()=>({objects:[{type:'Catalog',name:'Items',source_ref:objectRef}]});
 f.client.metadataObject=async()=>({object:{source_ref:objectRef,modules:{items:[{source_ref:module}]},
   form_documents:{items:[{source_ref:form},{source_ref:{...form,layer_id:'other'}}]}}});
 f.client.source=async(file,consume)=>{assert.equal(file,form);reads++;consume(handle);};
 const group=(await f.metadata.roots())[0], object=(await f.metadata.children(group.token))[0];
 const children=await f.metadata.children(object.token);
 assert.equal(children.length,2);assert.equal(reads,0);
 const node=children[1];assert.equal(node.kind,'metadata-edt-form');
 const item=f.panels.get('rentgen.metadata').treeDataProvider.getTreeItem(node);
 assert.equal(item.label,'Item');
 assert.equal(item.accessibilityInformation.label,'Item, Обработчики формы EDT, base, '+form.relative_path);
 for(let i=0;i<2;i++){
   const rows=await f.metadata.children(node.token);
   assert.equal(rows.length,1);assert.equal(rows[0].handler,'WhenChanged');assert.equal(rows[0].ref,module);
 }
 assert.equal(reads,2);
 f.client.source=async(file,consume)=>{f.select(snapshot('b'));consume(handle);};
 assert.deepEqual(await f.metadata.children(node.token),[]);assert.equal(parses,2);assert.equal(f.minted.size,0);
 await assert.rejects(f.metadata.children(node.token),/UNKNOWN_VIEW_HANDLE/);
});

test('the metadata prompt stays with its original generation, even after returning to the same snapshot',async()=>{
  for (const command of ['rentgen.pickMetadata','rentgen.searchMetadata']) {
    for (const change of ['switch','newer','cancel','trust','dispose']) {
      const f=fixture(),waiting=deferred();
      f.window.showInputBox=()=>waiting.promise;
      f.window.showQuickPick=()=>assert.fail('obsolete prompt reached object selection');
      const pending=f.commands.get(command)();
      if (change==='switch') {f.select(snapshot('b'));f.select(snapshot('a'));}
      if (change==='newer') await f.metadata.search('latest');
      if (change==='trust') f.trust(false);
      if (change==='dispose') f.dispose();
      waiting.resolve(change==='cancel'?undefined:'old');
      if (change==='trust' || change==='dispose') await assert.rejects(pending,/TRUST_REQUIRED/);
      else assert.equal(await pending,null);
      assert.deepEqual(f.requests.map(row=>row[2]),change==='newer'?['latest']:[]);
      if (change!=='dispose') f.dispose();
    }
  }
});

test('pick an event through equal names, pages and Back using the exact registered source',async()=>{
  const f=fixture(), seen=[];
  const path='Documents/Order/Forms/Item/Ext/Form';
  const source=(layer,relative_path)=>({...ref(snapshot('a'),relative_path),layer_id:layer});
  f.window.showInputBox=async options=>{assert.equal(options.value,'');return 'Срок поставки';};
  f.client.metadataSearch=async(selected,{query,offset})=>{
    seen.push([selected,query,offset]);
    const object=layer=>({type:'Document',name:'Order',source_ref:source(layer,'Documents/Order.xml'),
      matched_field:{name:'DueDate',synonym:'Срок поставки'}});
    return {objects:offset?[object('base'),object('addon')]:[object('other')],
      index:{scanned:0,reused:3,partial:[],duplicateOwners:0},returned:offset?2:1,total_matches:3,next_offset:offset?null:1};
  };
  f.client.metadataObject=async(s,owner)=>{
    const layer=owner.layer_id;
    return {object:{source_ref:owner,modules:{items:[{source_ref:source(layer,path+'/Module.bsl')}]},
      form_documents:{items:[{source_ref:source(layer,path+'.xml'),events:{items:[layer==='base'?'Probe':'Other']}}]}}};
  };
  const sequence=['Следующая страница','Предыдущая страница','Следующая страница','base','Назад','addon','Other'];
  f.window.showQuickPick=async(options,config)=>{
    const target=sequence.shift();
    assert.ok(config.matchOnDescription && config.matchOnDetail);
    if (target==='base'||target==='addon') {
      const objects=options.filter(x=>x.label==='Document · Order');
      assert.equal(objects.length,2);
      assert.ok(objects.every(x=>x.detail==='Documents/Order.xml' && x.description.includes('Срок поставки')));
      return objects.find(x=>x.description.startsWith(target+' ·'));
    }
    const item=options.find(x=>x.label.includes(target));
    assert.ok(item);
    if (target==='Other') assert.equal(item.description,'addon/'+path+'/Module.bsl');
    return item;
  };
  const chosen=await f.commands.get('rentgen.pickMetadata')();
  assert.deepEqual(sequence,[]);
  assert.deepEqual(seen,[0,1,0,1].map(n=>[snapshot('a'),'Срок поставки',n]));
  assert.equal(f.opened.length,1);
  assert.deepEqual(chosen,source('addon',path+'/Module.bsl'));
  assert.equal(f.opened[0][0],'rentgen.openSelection');
  assert.deepEqual(f.opened[0][1],'source-4');
  f.dispose();
});

test('a stale keyboard choice cannot reopen a source or a replacement with the same label',async()=>{
  for (const change of ['switch','refresh','lost','cancel','copy']) {
    const f=fixture();
    f.window.showInputBox=async()=> 'Одинаковое имя';
    let picks=0;
    f.window.showQuickPick=async items=>{
      if (++picks===1) return items[1];
      assert.equal(items[0].description,'base/Documents/Первый/Ext/Module.bsl');
      if (change==='switch') {f.select(snapshot('b'));f.select(snapshot('a'));}
      if (change==='refresh') await f.metadata.refresh();
      if (change==='lost') f.trust(false);
      if (change==='copy') return {...items[0]};
      return change==='cancel'?undefined:items[0];
    };
    assert.equal(await f.commands.get('rentgen.pickMetadata')(),null);
    assert.equal(picks,2);
    assert.deepEqual(f.opened,[]);
    f.dispose();
  }
});
