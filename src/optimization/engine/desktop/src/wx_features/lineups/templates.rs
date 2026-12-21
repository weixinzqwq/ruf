//! Portable requirements never contain the original player's instance IDs.
use super::*;

#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
#[serde(deny_unknown_fields)]
struct Roll {
    id: u32,
    lv: u32,
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
#[serde(deny_unknown_fields)]
struct Goal {
    ti: u32,
    rws: Vec<Roll>,
    ss: bool,
    sid: Option<u32>,
    sws: Vec<Roll>,
    unresolved: bool,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Slot {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    equipment: Option<Vec<u32>>,
    race_id: u32,
    soul_cards: Option<[u32; 5]>,
    soul_artifacts: Option<[Option<Goal>; 2]>,
    crystal_keys: Option<[u32; 2]>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Template {
    schema_version: u32,
    pub name: String,
    pets: Vec<Slot>,
}

pub(super) type Templates = BTreeMap<String, Template>;

pub(super) fn load(dir: &Path) -> Result<Templates, String> {
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mut out = Templates::new();
    for file in fs::read_dir(dir).map_err(|e| e.to_string())? {
        let path = file.map_err(|e| e.to_string())?.path();
        if path.extension().and_then(|v| v.to_str()) != Some("json") { continue; }
        let file = fs::File::open(&path).map_err(|e| e.to_string())?;
        let t: Template = serde_json::from_reader(file.take(1_048_576))
            .map_err(|e| format!("通用模板 {} 无法读取：{e}", path.display()))?;
        validate_name(&t.name)?;
        if t.schema_version != 2 || !(1..=6).contains(&t.pets.len())
            || t.pets.iter().any(|p| p.race_id == 0 || p.soul_artifacts.iter().flatten().flatten().any(|g|g.ti==0))
            || out.insert(t.name.clone(),t).is_some() {
            return Err(format!("模板版本、内容或名称重复：{}",path.display()));
        }
    }
    Ok(out)
}

pub(super) fn write(dir:&Path, template:&Template) -> Result<(),String> {
    validate_name(&template.name)?;
    let lock = OpenOptions::new().read(true).write(true).create(true).truncate(false)
        .open(dir.join("templates.lock")).map_err(|e|e.to_string())?;
    lock.try_lock().map_err(|_|"另一播放器正在保存模板")?;
    let path=dir.join(format!("template-{}.json",template.name));
    if path.exists() || load(dir)?.contains_key(&template.name) {return Err("通用模板已存在，请另起名字".into());}
    crate::aoqi_storage::atomic_write(&path,&serde_json::to_vec_pretty(template).map_err(|e|e.to_string())?)
}

#[derive(Deserialize)]
struct Item {
    ui:u32, pi:i64, ti:u32, ry:bool, lk:bool, ss:bool,
    rws:Vec<Value>, sws:Vec<Value>, sid:Option<u32>,
    #[serde(flatten)]
    extra:BTreeMap<String,Value>,
}

impl Item {
    fn goal(&self)->Result<Goal,String> {
        let rolls=|a:&[Value]| a.iter().map(|r|serde_json::from_value(json!({"id":r["id"],"lv":r["lv"]}))
            .map_err(|_|"魂器词条不完整".to_string())).collect::<Result<Vec<Roll>,String>>();
        let unresolved=(self.ss && self.sid.is_none()) || self.extra.iter().any(|(k,v)|
            (k.starts_with("ak") || k=="awk") && !v.is_null() && v!=false && v!=0 && !v.as_array().is_some_and(Vec::is_empty));
        Ok(Goal{ti:self.ti,rws:rolls(&self.rws)?,ss:self.ss,sid:if self.ss {self.sid} else {None},sws:rolls(&self.sws)?,unresolved})
    }
}

fn inventory(data:&Value)->Result<Vec<Item>,String> {
    serde_json::from_value(data["items"].clone()).map_err(|e|format!("魂器库存无效：{e}"))
}

impl Template {
    pub fn races(&self)->String {
        let mut seen = HashSet::new();
        self.pets.iter().filter(|p|seen.insert(p.race_id))
            .map(|p|p.race_id.to_string()).collect::<Vec<_>>().join(",")
    }
    pub fn capture(name:String, pets:Vec<Pet>,data:&Value)->Result<Self,String> {
        let items=inventory(data)?;
        let mut slots=Vec::new();
        let mut used=HashSet::new();
        for pet in pets {
            let mut goals=[None,None];
            if let Some(ref arts)=pet.soul_artifacts {
                for (i,art) in arts.iter().enumerate() {
                    let Some(a)=art else {continue};
                    let x=items.iter().find(|x|x.ui==a.instance_id && x.ti==a.config_id && x.pi==i64::from(pet.pet_id) && !x.ry)
                        .ok_or("背包与库存魂器归属不一致")?;
                    let g=x.goal()?;
                    let attrs=g.rws.iter().map(|r|format!("{}:{}",r.id,r.lv)).collect::<Vec<_>>().join("#");
                    let tt=data["tt"][pet.pet_id.to_string()].as_str().unwrap_or_default();
                    if !used.insert(x.ui) || tt.split('|').nth(i).and_then(|s|s.split(';').nth(2))!=Some(attrs.as_str()) {
                        return Err("魂器重复或背包与库存词条不一致".into());
                    }
                    goals[i]=Some(g);
                }
            }
            let equipment = serde_json::from_value(data["equipment"][pet.pet_id.to_string()].clone())
                .map_err(|_| "普通装备配置无效")?;
            slots.push(Slot{equipment,race_id:pet.race_id,soul_cards:pet.soul_cards,crystal_keys:pet.crystal_keys,
                soul_artifacts:pet.soul_artifacts.map(|_|goals)});
        }
        Ok(Self{schema_version:2,name,pets:slots})
    }
}

#[derive(Deserialize)]
#[serde(rename_all="camelCase")]
struct Candidate {
    equipment: Option<Vec<u32>>,
    power: Option<u32>,
    pet_id:u32,race_id:u32,name:String,level:Option<u32>,source:String,detail:Option<Pet>,bound:Option<Vec<u32>>,
}

pub(super) struct Preview {
    pub token:String,
    pub owner:u32,
    pub result:Value,
    template:Template,
    candidates:Vec<Candidate>,
    items:Vec<(Item,Goal)>,
    cards:Option<BTreeMap<u32,u32>>,
}

fn same_gear(slot: &Slot, pet: &Candidate) -> bool {
    slot.equipment.as_ref().is_some_and(|gear| !gear.is_empty() && Some(gear) == pet.equipment.as_ref())
}

fn recommend<'a>(slot: &Slot, pool: &[&'a Candidate]) -> Option<&'a Candidate> {
    let matching = pool.iter().any(|p| same_gear(slot, p));
    let mut best = pool.iter().copied().filter(|p| !matching || same_gear(slot,p));
    let first = best.next()?;
    let mut winner = first;
    let mut tied = false;
    for p in best {
        match p.power?.cmp(&winner.power?) {
            std::cmp::Ordering::Greater => { winner = p; tied = false; }
            std::cmp::Ordering::Equal => tied = true,
            std::cmp::Ordering::Less => {}
        }
    }
    (!tied).then_some(winner)
}

fn attrs(a:&[Roll])->String {
    a.iter().map(|r|format!("{}×{}",r.id,r.lv)).collect::<Vec<_>>().join("/")
}
fn describe(g:&Goal)->String {
    let mut text=format!("{} [{}]",g.ti,attrs(&g.rws));
    if g.ss || !g.sws.is_empty() {text+=&format!(" 赛季{} [{}]",g.sid.map(|v|v.to_string()).unwrap_or_else(||"?".into()),attrs(&g.sws));}
    text
}
fn amounts(cards:[u32;5])->BTreeMap<u32,u32> {
    let mut counts=BTreeMap::new();
    for id in cards {if id>0 {*counts.entry(id).or_default()+=1;}}
    counts
}

impl Preview {
    pub fn new(token:String,owner:u32,template:Template,data:&Value)->Result<Self,String> {
        let items=inventory(data)?.into_iter().map(|x| x.goal().map(|g|(x,g))).collect::<Result<Vec<_>,_>>()?;
        let candidates:Vec<Candidate>=serde_json::from_value(data["candidates"].clone()).map_err(|e|format!("候选资料无效：{e}"))?;
        let cards=serde_json::from_value(data["cards"].clone()).map_err(|_|"魂卡库存格式无效")?;
        let mut preview=Self{token,owner,template,items,candidates,cards,result:Value::Null};
        preview.choose(&vec![0;preview.template.pets.len()])?;
        Ok(preview)
    }

    pub fn choose(&mut self,choices:&[u32])->Result<(),String>{
        let slots=&self.template.pets;
        if choices.len()!=slots.len(){return Err("模板位置数量不符".into());}
        let mut rows=Vec::new();
        let mut selected=Vec::new();
        let mut used=HashSet::new();
        let mut taken=HashSet::new();
        let mut counts=BTreeMap::new();
        for slot in slots {*counts.entry(slot.race_id).or_insert(0)+=1;}
        for (slot,&choice) in slots.iter().zip(choices) {
            let pool:Vec<_>=self.candidates.iter().filter(|p|p.race_id==slot.race_id).collect();
            let suggested = recommend(slot, &pool);
            let pick=if choice!=0 {
                Some(*pool.iter().find(|p|p.pet_id==choice).ok_or("所选个体不属于当前候选列表")?)
            } else if counts[&slot.race_id]==1 { suggested } else { None };
            if let Some(p)=pick {
                if !used.insert(p.pet_id){return Err("同一只亚比不能占用两个位置".into());}
                for (x,_) in &self.items {
                    if x.pi!=i64::from(p.pet_id){continue;}
                    let replaceable=p.detail.as_ref().and_then(|d|d.soul_artifacts.as_ref()).zip(slot.soul_artifacts.as_ref())
                        .is_some_and(|(a,g)|a.iter().zip(g).any(|(a,g)|a.as_ref().is_some_and(|a|a.instance_id==x.ui)&&g.is_some()));
                    if !replaceable {taken.insert(x.ui);}
                }
            }
            selected.push(pick);
            let options:Vec<_>=pool.iter().map(|p|{
                let mut text=format!("{} · {} · {} · Lv.{}",p.name,p.pet_id,p.source,p.level.map(|l|l.to_string()).unwrap_or_else(||"?".into()));
                text+=&format!(" · 战力 {} · 装备 {}{}",
                    p.power.map(|n|n.to_string()).unwrap_or_else(||"未知".into()),
                    p.equipment.as_ref().map(|a|json!(a).to_string()).unwrap_or_else(||"未知".into()),
                    if same_gear(slot,p) {"（一致）"} else {""});
                if let Some(d)=&p.detail {
                    let art=self.items.iter().filter(|(x,_)|x.pi==i64::from(p.pet_id)).map(|(_,g)|describe(g)).collect::<Vec<_>>().join("、");
                    text+=&format!(" · 卡 {} · 器 {} · 钥 {}",json!(d.soul_cards),art,json!(d.crystal_keys));
                } else {text+=" · 详情待复核";}
                json!({"id":p.pet_id,"text":text})
            }).collect();
            rows.push(json!({"race":slot.race_id,"equipment":slot.equipment,
                "suggested":suggested.map(|p|p.pet_id),"gearMatch":suggested.is_some_and(|p|same_gear(slot,p)),"selected":pick.map_or(0,|p|p.pet_id),"options":options,
                "shortage":counts[&slot.race_id]>pool.len(),"cards":slot.soul_cards,"keys":slot.crystal_keys,"goals":slot.soul_artifacts}));
        }
        // Each exact signature forms an independent complete bipartite group.
        // Reserve all in-place matches first, then consume free items before transfers.
        let mut notes=vec![Vec::<String>::new();slots.len()];
        let mut blocked=vec![false;slots.len()];
        let mut stock=self.cards.clone().unwrap_or_default();
        let mut needs=Vec::new();
        for (i,(s,p)) in slots.iter().zip(&selected).enumerate(){
            let Some(p)=p else {blocked[i]=true;continue};
            let d=p.detail.as_ref();
            if d.is_none() || p.source.contains("展示") {blocked[i]=true;notes[i].push("详情或展示状态待复核".into());}
            if let Some(cards)=s.soul_cards {
                if let Some(current)=d.and_then(|d|d.soul_cards) {
                    let existing=amounts(current);
                    let mut ok=true;
                    for (id,n) in amounts(cards){
                        let need=n.saturating_sub(*existing.get(&id).unwrap_or(&0));
                        let left=stock.entry(id).or_default();
                        if need>*left {
                            ok=false;blocked[i]=true;
                            notes[i].push(if self.cards.is_some(){format!("魂卡 {id} 缺 {} 张（不拆其他宠）",need-*left)}else{"魂卡库存待复核".into()});
                        }
                        *left=left.saturating_sub(need);
                    }
                    if ok {notes[i].push("魂卡数量满足".into());}
                } else {blocked[i]=true;notes[i].push("魂卡配置待复核".into());}
            }
            if let Some(keys)=s.crystal_keys {
                if let Some(actual)=d.and_then(|d|d.crystal_keys) {
                    let mut ok=true;
                    for (k,now) in keys.into_iter().zip(actual) {
                        if k==now {continue;}
                        if k>0 && p.bound.as_ref().is_some_and(|b|b.contains(&k)){continue;}
                        ok=false;blocked[i]=true;
                        notes[i].push(if k==0 {"晶钥需清空，暂不支持".into()} else if p.bound.is_none(){format!("晶钥 {k} 绑定待复核")} else {format!("晶钥 {k} 未绑定")});
                    }
                    if ok {notes[i].push("晶钥已装备或已绑定".into());}
                }else{blocked[i]=true;notes[i].push("晶钥配置待复核".into());}
            }
            if let Some(arts)=&s.soul_artifacts {
                let here=d.and_then(|d|d.soul_artifacts.as_ref());
                if here.is_none(){blocked[i]=true;notes[i].push("当前魂器槽待复核".into());}
                for (j,g) in arts.iter().enumerate(){
                    let Some(g)=g else {continue};
                    let current=here.and_then(|a|a[j].as_ref()).map(|a|a.instance_id);
                    if let Some((x,_))=self.items.iter().find(|(x,a)|Some(x.ui)==current && x.pi==i64::from(p.pet_id) && !x.ry && a==g){
                        taken.insert(x.ui);
                        notes[i].push(format!("魂器 {} · 原位 {}",j+1,x.ui));
                        if g.unresolved{blocked[i]=true;notes[i].push("扩展属性待复核".into());}
                    }else{needs.push((i,j,g));}
                }
            }
        }
        for (i,j,g) in needs {
            let matched=self.items.iter().filter(|(x,a)|!x.ry && !taken.contains(&x.ui) && a==g)
                .min_by_key(|(x,_)|(x.pi>0,x.lk,x.ui));
            if let Some((x,_))=matched{
                taken.insert(x.ui);
                let origin=if x.pi>0{format!("需从个体 {} 调配",x.pi)}else{"空闲".into()};
                notes[i].push(format!("魂器 {} · {} · {origin}",j+1,x.ui));
                if g.unresolved || x.lk || selected.iter().any(Option::is_none) {
                    blocked[i]=true;
                    notes[i].push("扩展属性、锁定或未选定位置待复核".into());
                }
            }else{
                blocked[i]=true;
                let other=self.items.iter().filter(|(x,_)|x.ti==g.ti).map(|(x,a)|{
                    let why=if x.ry{"回收中"}else if taken.contains(&x.ui){"已分配或保留"}else if a.unresolved!=g.unresolved{"扩展属性待核"}else{"词条或赛季不符"};
                    format!("{} {} {why}",x.ui,describe(a))
                }).take(3).collect::<Vec<_>>();
                notes[i].push(format!("魂器 {} 无可用匹配 · {}",j+1,if other.is_empty(){"未拥有该款".into()}else{other.join("；")}));
            }
        }
        for (i,row) in rows.iter_mut().enumerate(){
            row["issues"]=json!(blocked[i]);row["notes"]=json!(notes[i]);
        }
        self.result=json!({"name":self.template.name,"rows":rows,"blocked":blocked.iter().filter(|v|**v).count(),"token":self.token});
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn item(ui:u32,pi:u32)->Value {
        json!({"ui":ui,"pi":pi,"ti":9,"ss":true,"sid":2,"lk":false,"ry":false,
            "rws":[{"id":1,"lv":6,"lk":true},{"id":1,"lv":6}],"sws":[{"id":5,"lv":3}]})
    }
    fn template()->Template {
        let p=serde_json::from_value(json!({"petId":999,"raceId":7,"name":"source","soulCards":[11,0,0,0,0],
            "crystalKeys":[22,0],"soulArtifacts":[{"configId":9,"instanceId":888},null]})).unwrap();
        Template::capture("跨号".into(),vec![p],&json!({"items":[item(888,999)],"tt":{"999":"888;9;1:6#1:6|"}})).unwrap()
    }
    fn candidate(id:u32,race:u32)->Value {
        json!({"petId":id,"raceId":race,"name":"target","source":"仓库","bound":[22],
            "detail":{"petId":id,"raceId":race,"name":"target","soulCards":[0,0,0,0,0],
            "crystalKeys":[0,0],"soulArtifacts":[null,null]}})
    }
    fn run(t:Template,data:Value)->Preview {
        Preview::new("preview-1".into(),2,t,&data).unwrap()
    }
    #[test]
    fn portable_roundtrip_and_cross_role() {
        let dir=std::env::temp_dir().join(format!("template-test-{}",std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let t=template();
        let raw=serde_json::to_string(&t).unwrap();
        for key in ["owner","petId","instanceId","888","999","source","lk"] { assert!(!raw.contains(key)); }
        write(&dir,&t).unwrap();
        assert!(write(&dir,&t).is_err());
        let saved=load(&dir).unwrap().remove("跨号").unwrap();
        fs::remove_dir_all(dir).unwrap();
        let p=run(saved,json!({"candidates":[candidate(3,7)],"items":[item(42,4),item(43,0)],"cards":{"11":1}}));
        assert_eq!(p.result["blocked"],0);
        assert_eq!(p.result["rows"][0]["selected"],3);
        assert!(p.result["rows"][0]["notes"].to_string().contains("43"));
    }
    #[test]
    fn mismatched_rolls_season_recycle_and_unknown() {
        for key in ["level","season","count","recycle","unknown"] {
            let mut x=item(44,0);
            match key {
                "level"=>x["rws"][1]["lv"]=json!(5),
                "season"=>x["sid"]=json!(3),
                "count"=>x["rws"]=json!([{"id":1,"lv":6}]),
                "recycle"=>x["ry"]=json!(true),
                _=>x["akt"]=json!(28),
            }
            let p=run(template(),json!({"candidates":[candidate(3,7)],"items":[x],"cards":{"11":1}}));
            assert_eq!(p.result["blocked"],1,"{key}");
        }
    }
    #[test]
    fn disambiguate_reserve_and_never_double_count() {
        let mut t=template();
        t.pets.push(t.pets[0].clone());
        let mut b=candidate(4,7);
        b["detail"]["soulArtifacts"][0]=json!({"instanceId":44,"configId":9});
        let mut p=run(t.clone(),json!({"candidates":[candidate(3,7),b],"items":[item(44,4)],"cards":{"11":1}}));
        assert_eq!(p.result["blocked"],2);
        assert!(p.choose(&[3,3]).is_err());
        assert!(p.choose(&[3,99]).is_err());
        p.choose(&[3,4]).unwrap();
        assert!(p.result["rows"][0]["notes"].to_string().contains("无可用"));
        assert!(p.result["rows"][1]["notes"].to_string().contains("原位"));
        assert!(p.result["rows"][1]["notes"].to_string().contains("缺 1"));
        t.pets[1].soul_artifacts=Some([None,None]);
        let mut p=run(t,json!({"candidates":[candidate(3,7),b],"items":[item(44,4)],"cards":{"11":2}}));
        p.choose(&[3,4]).unwrap();
        assert!(p.result["rows"][0]["notes"].to_string().contains("保留"));
    }
    #[test]
    fn gear_first_power_second_manual_override_and_ties() {
        let mut t=template();
        t.pets[0].equipment=Some(vec![200,201]);
        let mut a=candidate(3,7);
        let mut b=candidate(4,7);
        a["equipment"]=json!([200,201]); a["power"]=json!(300);
        b["equipment"]=json!([202]); b["power"]=json!(500);
        let mut p=run(t.clone(),json!({"candidates":[a,b],"items":[]}));
        assert_eq!(p.result["rows"][0]["selected"],3);
        p.choose(&[4]).unwrap();
        assert_eq!(p.result["rows"][0]["selected"],4);
        b["equipment"]=json!([200,201]);
        let select=|a:&Value,b:&Value|run(t.clone(),json!({"candidates":[a,b],"items":[]})).result["rows"][0]["selected"].clone();
        assert_eq!(select(&a,&b),4);
        b["power"]=json!(300);
        assert_eq!(select(&a,&b),0);
        b["power"]=Value::Null;
        assert_eq!(select(&a,&b),0);
        t.pets.push(t.pets[0].clone());
        assert_eq!(t.races(),"7");
    }
    #[test]
    fn unbound_key_or_unknown_detail_is_not_ready(){
        let mut c=candidate(3,7);
        c["bound"]=json!([]);
        for detail in [c["detail"].clone(),Value::Null]{
            c["detail"]=detail;
            let p=run(template(),json!({"candidates":[c],"items":[item(44,0)],"cards":{"11":1}}));
            assert_eq!(p.result["blocked"],1);
        }
    }
}
