'use strict';
// Transport between existing per-run directories and the import-free Rust
// decision function. Never dispatch a second operation during inspection.
const fs = require('node:fs/promises');
const path = require('node:path');

function requireValid(ok) { if (!ok) throw new Error('RUN_RECOVERY_INVALID'); }
async function regular(file,limit) {
  const stat=await fs.lstat(file);
  requireValid(stat.isFile() && stat.nlink===1 && stat.size>0 && stat.size<=limit);
  const f=await fs.open(file,'r');
  try {
    const opened=await f.stat();
    requireValid(opened.dev===stat.dev && opened.ino===stat.ino && opened.nlink===1);
    const bytes=Buffer.alloc(stat.size+1);
    const {bytesRead}=await f.read(bytes,0,bytes.length,0);
    requireValid(bytesRead===stat.size);
    return bytes.subarray(0,bytesRead);
  } finally { await f.close(); }
}

function runLifecycle({rustIndex,folder,kind,check,cancelled}) {
  const operation=rustIndex?.operation;
  async function runDirectory(id) {
    check();
    requireValid((await fs.lstat(folder)).isDirectory());
    const run=path.join(folder,id);
    requireValid((await fs.lstat(run)).isDirectory());
    check();
    return run;
  }
  async function interrupt(id,request,dispatched) {
    const file=path.join(await runDirectory(id),'interruption.json');
    const {marker}=operation({op:'stop',kind,id,dispatched,cancel_requested:cancelled()},request);
    requireValid(typeof marker==='string' && Buffer.byteLength(marker)<=1024);
    const pending=file+'.pending';
    const f=await fs.open(pending,'wx',0o600);
    try {
      check();
      await f.writeFile(marker);
      await f.sync();
    } finally { await f.close(); }
    check();
    await fs.rename(pending,file);
  }
  async function submit(id,original,cancelCode,send) {
    check();
    // Bind the very same compact bytes the producer just synchronized.
    // Never take the identity for a stop record from a later disk read.
    requireValid(Buffer.isBuffer(original) && original.length<=65536);
    let dispatched=false;
    try {
      if (cancelled()) throw new Error(cancelCode);
      dispatched=true;
      return await send();
    } catch (error) {
      if (operation) {
        check();
        try { await interrupt(id,original,dispatched); }
        catch (failure) {
          check();
          throw new Error('RUN_INTERRUPTION_NOT_RECORDED',{cause:failure});
        }
      }
      throw error;
    }
  }
  async function inspect(intent,result,request=result.request) {
    if (!operation) return result;
    // This second read detects replacement while Core reauthorized the
    // draft or delivered the result. It must precede disclosure to the UI.
    const run=await runDirectory(intent.id);
    const bytes=await regular(path.join(run,'request.json'),65536);
    requireValid(bytes.equals(Buffer.from(JSON.stringify(intent))));
    let marker;
    try {
      marker = new TextDecoder('utf-8',{fatal:true,ignoreBOM:true}).decode(await regular(path.join(run,'interruption.json'),1024));
    } catch (error) { if (error.code!=='ENOENT') throw error; }
    check();
    const {recovery}=operation({op:'read',kind,id:intent.id,marker,status:result.status,request},bytes);
    requireValid(recovery?.schema===1 && recovery.automatic_retry===false && recovery.evidence==='local_unattested');
    return {...result,recovery};
  }
  return {submit,inspect};
}

function interruptionMessage(result) {
  if (result.recovery?.state==='canceled') return 'Проверка отменена до отправки команды. Повторного запуска не было.';
  if (result.recovery?.state==='outcome_unknown') return result.recovery.cancel_requested ?
    'Отмена запрошена. Завершение процесса не подтверждено. Повторного запуска не было.' :
    'Исход проверки неизвестен. Сначала получите результат по номеру запуска. Автоматического повтора нет.';
}
module.exports={runLifecycle,interruptionMessage};
