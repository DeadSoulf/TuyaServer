/* Shared property navigation model for HomeAiServer web and Android WebView.
 * No network or storage assumptions: the Rust API remains the source of truth.
 */
export const DEFAULT_SPACES = Object.freeze([
  {id:'dacha',name:'Дача',kind:'property',parent_id:null},
  {id:'dacha-house',name:'Дом',kind:'building',parent_id:'dacha'},
  {id:'dacha-house-floor-1',name:'Первый этаж',kind:'floor',parent_id:'dacha-house'},
  {id:'dacha-house-floor-2',name:'Второй этаж',kind:'floor',parent_id:'dacha-house'},
  {id:'dacha-house-attic',name:'Чердак',kind:'floor',parent_id:'dacha-house'},
  {id:'dacha-garage',name:'Гараж',kind:'building',parent_id:'dacha'},
  {id:'dacha-canopy',name:'Навес',kind:'building',parent_id:'dacha'},
  {id:'dacha-bath',name:'Баня',kind:'building',parent_id:'dacha'},
  {id:'apartment',name:'Квартира',kind:'property',parent_id:null}
]);
const KINDS=new Set(['property','building','floor','room']);
export function validateSpaces(spaces) {
  if(!Array.isArray(spaces)) throw new TypeError('spaces must be an array');
  const byId=new Map();
  for(const s of spaces){
    if(!s||typeof s.id!=='string'||!s.id||typeof s.name!=='string'||!s.name.trim()||!KINDS.has(s.kind)||byId.has(s.id))
      throw new Error('Invalid or duplicate space');
    byId.set(s.id,s);
  }
  for(const s of spaces){
    if(s.parent_id==null){if(s.kind!=='property')throw new Error('Only properties may be roots');continue;}
    const p=byId.get(s.parent_id);
    if(!p)throw new Error('Missing parent: '+s.id);
    if(!({property:['building','floor','room'],building:['floor','room'],floor:['room'],room:[]}[p.kind]).includes(s.kind))
      throw new Error('Invalid hierarchy: '+s.id);
    const seen=new Set([s.id]);let cursor=p;
    while(cursor){if(seen.has(cursor.id))throw new Error('Cycle');seen.add(cursor.id);cursor=cursor.parent_id==null?null:byId.get(cursor.parent_id);}
  }
  return byId;
}
export function childrenOf(spaces,parentId=null){
  validateSpaces(spaces);
  return spaces.filter(s=>(s.parent_id??null)===parentId);
}
export function breadcrumbs(spaces,id){
  const byId=validateSpaces(spaces),result=[];let current=byId.get(id);
  if(!current)throw new Error('Unknown space: '+id);
  while(current){result.unshift(current);current=current.parent_id==null?null:byId.get(current.parent_id);}
  return result;
}
export function renderSpacePicker(container,spaces,{parentId=null,onSelect=()=>{}}={}){
  validateSpaces(spaces);
  if(parentId!==null&&!spaces.some(s=>s.id===parentId))throw new Error('Unknown parent');
  const doc=container.ownerDocument;
  container.replaceChildren();
  const list=doc.createElement('div');list.className='space-picker';
  for(const s of childrenOf(spaces,parentId)){
    const button=doc.createElement('button');button.type='button';button.className='space-picker__item';
    const title=doc.createElement('strong');title.textContent=s.name;
    const detail=doc.createElement('small');detail.textContent={property:'Объект',building:'Постройка',floor:'Этаж',room:'Помещение'}[s.kind];
    button.append(title,detail);button.addEventListener('click',()=>onSelect(s));
    list.append(button);
  }
  container.append(list);
  return list;
}
