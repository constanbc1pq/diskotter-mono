// Crawl offline, check localization, unsupported scripts, broken links and viewports.
const {chromium}=require('playwright-core')
const fs=require('node:fs')
const path=require('node:path')
const {pathToFileURL,fileURLToPath}=require('node:url')
const assert=require('node:assert/strict')
const root=path.resolve('apps/web/dist')
async function main(){
 const browser=await chromium.launch({channel:'chrome'})
 try{
   const page=await browser.newPage({javaScriptEnabled:false})
   await page.context().setOffline(true)
   const titles=new Set(),desc=new Set(),urls=new Set()
   const queue=['en','zh'].map(lang=>path.join(root,lang,'tools/mp4-check/index.html'))
   for(const file of queue){
     if(urls.has(file))continue
     urls.add(file)
     await page.goto(pathToFileURL(file).href)
     assert.equal(await page.locator('h1').count(),1)
     const name=await page.title()
     const text=await page.locator('meta[name=description]').getAttribute('content')
     assert.ok(name && text && !titles.has(name)&&!desc.has(text))
     titles.add(name)
     desc.add(text)
     assert.equal(await page.locator('link[hreflang]').count(),2)
     assert.equal(await page.locator('meta[name=robots]').getAttribute('content'),'noindex')
     for(const w of [375,820,1440]){
       await page.setViewportSize({width:w,height:900})
       assert.equal(await page.evaluate(()=>document.body.scrollWidth>window.innerWidth),false,file+' '+w)
     }
     for(const dest of await page.locator('a').evaluateAll(nodes=>nodes.map(v=>v.href))){
       if(dest.startsWith('https://'))continue
       const next=fileURLToPath(dest)
       assert.ok(next.startsWith(root+path.sep)&&fs.existsSync(next),next)
       if(!urls.has(next))queue.push(next)
     }
     console.log(path.relative(root,file),'OK')
   }
   assert.equal(urls.size,14)
 }finally{await browser.close()}
}
main().catch(e=>{console.error(e);process.exitCode=1})
