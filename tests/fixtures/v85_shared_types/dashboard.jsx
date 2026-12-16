state factor=2;
state other=0;
state show_all=true;
collection groups={schema:{weight:'number'},capacity:2,rows:[{id:'a',values:{weight:2}},{id:'b',values:{weight:5}}]};
collection runs={schema:{cost:'number',label:'text'},capacity:3,rows:[{id:'x',values:{cost:3,label:'Schema'}},{id:'y',values:{cost:4,label:'Recovery'}},{id:'z',values:{cost:7,label:'Serving'}}]};
derive group_count=length(filter(groups,g=>true));
derive run_count=length(map(runs,r=>r));
component Cell(){
  state extra=0;
  derive cost=group.weight*run.cost*factor;
  derive score=cost+extra;
  <Card title={concat(group.id,' / ',run.label)}>
    <Value label={concat('Score ',group.id,'-',run.id)} value={score}/>
    <Button label={concat('Bump ',group.id,'-',run.id)} onClick={()=>setExtra(extra+1)}/>
  </Card>
}
<Column>
  <Box style={{direction:'row',wrap:true,gap:8}}>
    <Button label='Unrelated' onClick={()=>setOther(other+1)}/>
    <Button label='Change factor' onClick={()=>setFactor(factor+1)}/>
    <Button label='Move X' onClick={()=>move(runs,'x')}/>
    <Button label='Change X' onClick={()=>update(runs,'x',{cost:9})}/>
    <Button label='Toggle groups' onClick={()=>set(show_all,!show_all)}/>
    <Button label='Remove X' onClick={()=>remove(runs,'x')}/>
    <Button label='Restore X' onClick={()=>insert(runs,'x',{cost:3,label:'Schema'})}/>
  </Box>
  <Value label={concat('Unrelated count / ',group_count,' × ',run_count)} value={other}/>
  <For each={groups} as='group' filter={show_all||group.id=='a'}>
    <Card title={concat('Group ',group.id)}>
      <For each={runs} as='run' style={{direction:'grid',min_column_width:180,gap:8}}><Cell key='cell'/></For>
    </Card>
  </For>
</Column>
