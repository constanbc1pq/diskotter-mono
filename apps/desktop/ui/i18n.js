'use strict'
const el=id=>document.getElementById(id)
// Text bindings are attached to nodes, never to file contents or rendered strings.
// Each update replaces only the text it owns. Open details, inputs and media stay live.
const uiLanguage=(()=>{
  const storageKey='diskotter.mac.language.v1'
  const bindings=new WeakMap()
  let language='en'
  const resolve=value=>typeof value==='function'?value():value
  function message(key,...values){
    const pair=desktopCopy[key]
    if(!pair)throw new Error('Missing message '+key)
    return ()=>pair[language==='zh-CN'?1:0].replace(/\{(\d+)\}/g,(_,i)=>String(resolve(values[i])??''))
  }
  function join(separator,...parts){
    return ()=>parts.map(resolve).filter(v=>v!==null&&v!==undefined&&v!=='').join(separator)
  }
  function attach(node,slot,update){
    let group=bindings.get(node)
    if(!group){
      group=new Map()
      bindings.set(node,group)
      node.setAttribute('data-localized','')
    }
    group.set(slot,update)
    update()
  }
  function text(node,value){
    const target=document.createTextNode('')
    node.replaceChildren(target)
    attach(node,'text',()=>{target.data=String(resolve(value)??'')})
  }
  function attribute(node,name,value){
    attach(node,name,()=>node.setAttribute(name,resolve(value)))
  }
  function option(label,value){
    const node=OtterUI.option('',value)
    text(node,label)
    return node
  }
  function code(name){
    if(!name)return ''
    const key='term.'+name
    return Object.hasOwn(desktopCopy,key)?message(key):String(name).replaceAll('_',' ')
  }
  function formatNumber(value,places){
    return ()=>Number(value).toLocaleString(language,places===undefined?{}:{minimumFractionDigits:places,maximumFractionDigits:places})
  }
  function date(ns){
    const instant=new Date(Number(ns)/1e6)
    return ns&&Number.isFinite(instant.getTime())?()=>instant.toLocaleString(language):message('term.unknown')
  }
  function apply(value){
    language=value
    document.documentElement.lang=value
    for(const node of document.querySelectorAll('.ot-clear'))node.setAttribute('aria-label',OtterUI.label('Clear search','清空搜索'))
    for(const player of document.querySelectorAll('.ot-player'))player.refreshLabels()
    for(const button of document.querySelectorAll('[data-language]')){
      button.setAttribute('aria-pressed',String(button.dataset.language===value))
    }
    for(const node of document.querySelectorAll('[data-localized]')){
      for(const update of bindings.get(node).values())update()
    }
  }
  function preferred(system){
    try{
      const saved=localStorage.getItem(storageKey)
      if(saved==='zh-CN'||saved==='en')return saved
    }catch{}
    if(system==='zh-CN'||system==='en')return system
    return /^zh(?:-|$)/i.test(navigator.languages?.[0]||navigator.language)?'zh-CN':'en'
  }
  async function change(next,persist=true){
    if(!['zh-CN','en'].includes(next))return
    const controls=document.querySelectorAll('[data-language]')
    const notice=document.getElementById('language-notice')
    for(const button of controls)button.disabled=true
    try{
      await window.__TAURI__.core.invoke('set_language',{language:next})
      apply(next)
      notice.hidden=true
      if(persist){
        try{localStorage.setItem(storageKey,next)}
        catch{text(notice,message('language.session'));notice.hidden=false}
      }
    }catch{
      text(notice,message('language.error'))
      notice.hidden=false
    }finally{
      for(const button of controls)button.disabled=false
    }
  }
  async function init(mac,system){
    for(const node of document.querySelectorAll('[data-i18n]'))text(node,message(node.dataset.i18n))
    for(const attr of ['placeholder','aria-label']){
      for(const node of document.querySelectorAll('[data-'+attr+']')){
        attribute(node,attr,message(node.getAttribute('data-'+attr)))
      }
    }
    if(!mac)return
    document.getElementById('languages').hidden=false
    for(const button of document.querySelectorAll('[data-language]')){
      button.onclick=()=>change(button.dataset.language)
    }
    await change(preferred(system),false)
  }
  return {message,code,text,attribute,option,join,resolve,date,formatNumber,init,change,preferred,
    current:()=>language}
})()
const {message:tr,code:term,text:localText,attribute:localAttr,option:localOption,
       join:joinText,resolve:renderText,formatNumber:localNumber}=uiLanguage
const inline=(...parts)=>joinText('',...parts)
const separated=(...parts)=>joinText(' · ',...parts)
