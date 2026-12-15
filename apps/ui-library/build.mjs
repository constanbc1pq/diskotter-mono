// Vendored CSS lets both preview binaries and the offline web pages use the
// exact same components without a Node dependency in the release pipeline.
import { readFileSync, writeFileSync } from 'node:fs'
import { transformSync } from 'esbuild'
const components = ['button','checkbox','select','input','textarea','progress','badge','alert','card','range']
const read = path => readFileSync(new URL('./node_modules/daisyui/'+path,import.meta.url), 'utf8')
// The precompiled sheets repeat every rule for five responsive prefixes.
// Keep the default-size components, including their accessibility media rules.
const styles = components.map(name => {
  const css = read('components/'+name+'.css')
  const at = css.indexOf('@media (width>=640px)')
  return at < 0 ? css : css.slice(0,at)+'}'
}).join('\n')
const {code} = transformSync(styles, {
  loader:'css',target:['safari16','chrome104','firefox110'],minify:true, legalComments:'none',
  supported:{nesting:false}
})
const license = '/*! daisyUI '+JSON.parse(read('package.json')).version+'\n'+read('LICENSE')+'*/\n'
writeFileSync(new URL('../desktop/ui/kit/daisy.css',import.meta.url),license+code)
