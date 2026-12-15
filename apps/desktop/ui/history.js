'use strict'
let historyLabel=null,historyChoices=null
function resetHistory(){
 historyLabel=historyChoices=null
 el('history-pick').hidden=el('history-end').hidden=true
 el('history-version').replaceChildren()
 localText(el('history-help'),'')
}
function localPanel(key){
 const mac=prefs.mac&&key==='apple'
 el('local-panel').hidden=!mac&&!(localEnabled&&['folder','deleted'].includes(key))
 el('local-previous').hidden=mac
 localText(el('local-folder'),tr(mac?'mac.finder':'local.folder'))
 el('local-home').hidden=el('local-startup').hidden=!mac
 localText(el('local-trash'),tr(mac?'local.trash':'local.bin'))
 el('history-deep').checked=true
}
function showHistory(info){
 historyChoices=info
 el('source').hidden=false
 localText(el('source'),info.location)
 el('history-version').replaceChildren()
 for(const item of info.versions){
   const title=tr('local.'+item.kind)
   el('history-version').add(localOption(separated(title,item.label),item.id))
 }
 el('history-pick').hidden=false
 el('mac-devices').hidden=true
 el('history-end').hidden=false
 const backupOnly=prefs.mac&&!!info.deepBlocked&&info.versions.length===1&&info.versions[0].kind==='compare'
 el('history-version').hidden=document.querySelector('label[for=history-version]').hidden=backupOnly
 el('history-trash').hidden=!backupOnly
 const headline=info.unavailable?'local.snapshotDenied':'local.snapshotEmpty'
 localText(el('status'),tr(backupOnly&&!info.attempted?headline:'local.ready'))
 updateHistoryHelp()
}
function updateHistoryHelp(){
 const entry=historyChoices.versions[el('history-version').selectedIndex]
 const empty=entry.kind!=='trash'&&!historyChoices.versions.some(v=>v.kind==='snapshot')&& !historyChoices.attempted
 const why=historyChoices.unavailable?'local.cannotList':'local.noVersions'
 const tip=entry.kind==='snapshot'&&prefs.mac?'local.macSnapshot':'local.help.'+entry.kind
 const block=historyChoices.deepBlocked
 const reason=block?tr(block==='startup_encrypted'?'local.encrypted':'local.deepUnavailable'):''
 const explainEmpty=empty&&el('history-trash').hidden
 localText(el('history-help'),joinText(' ',explainEmpty?tr(why):'',reason,tr(tip)))
 el('history-deep').parentElement.hidden=entry.kind==='deep'
 localText(el('history-go'),tr(entry.kind==='compare'?'local.browse':entry.kind==='deep'?'local.deepGo':'local.go'))
}
async function openHistory(place,findAll=false){
 if(busy)return
 discard()
 controls(true)
 localText(el('status'),tr('local.looking'))
 localText(el('report'),'')
 try{
   const info=await invoke('history_locations',{place})
   if(info)showHistory(info)
   else localText(el('status'),tr('ready'))
 }catch(e){
   localText(el('status'),errorMessage(e,'error.history_unavailable'))
 }finally{ controls(false) }
 if(findAll&&place==='trash'&&historyChoices?.versions[0]?.kind==='trash'){
   el('history-deep').checked=true
   await searchHistory()
 }
}
for(const button of document.querySelectorAll('[data-local]'))button.onclick=()=>{
 if(busy)return
 const place=button.dataset.local
 if(prefs.mac){
   if(place==='folder')return macOpen('finder')
   return openHistory(place)
 }
 if(place==='trash'||place==='previous')return openHistory(place==='previous'?'folder':place)
 if(mode!=='folder')select('folder')
 return run(place)
}
el('history-version').onchange=updateHistoryHelp
el('history-end').onclick=()=>select(mode)
el('history-trash').onclick=()=>openHistory('trash',true)
el('history-go').onclick=searchHistory
async function searchHistory(){
 if(!historyChoices||busy)return
 const entry=historyChoices.versions[el('history-version').selectedIndex]
 const recursive=el('history-deep').checked
 const display=separated(tr('local.'+entry.kind),entry.label,tr(recursive?'scope.recursive':'scope.direct'))
 const key=entry.id
 const previous=historyChoices
 resetHistory()
 controls(true)
 el('progress').hidden=false
 el('progress').removeAttribute('value')
 localText(el('status'),tr('local.checking'))
 let ticket
 try{
   ticket=await invoke('history_open',{key,recursive})
   if(!ticket){
     if(entry.kind==='compare'){
       showHistory(previous)
       el('history-version').value=key
       updateHistoryHelp()
       return
     }
     const alternatives=previous.versions.filter(x=>x.id!==key)
     if(alternatives.length)showHistory({...previous,attempted:true,versions:alternatives})
     else select(mode)
     return
   }
   current=ticket
   controls(true)
   if(entry.kind==='deep'){
     el('mac-recursive').checked=recursive
     macEpoch=await macRpc('epoch')
     if(current!==ticket)return
     macObserve()
     await macBrowse(ticket)
     return
   }
   historyLabel=display
   const out=await invoke('start',{id:ticket.id})
   if(current!==ticket)return
   el('history-end').hidden=false
   renderSearch(out)
 }catch(e){
   if(!ticket||current===ticket){
     discard()
     const alternatives=previous.versions.filter(x=>x.id!==key)
     if(alternatives.length)showHistory({...previous,attempted:true,versions:alternatives})
     localText(el('status'),errorMessage(e,'error.history_unavailable','mac.error'))
   }
 }finally{
   el('progress').hidden=true
   controls(false)
 }
}
