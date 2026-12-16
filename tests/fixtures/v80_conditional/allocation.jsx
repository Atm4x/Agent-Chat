state advanced=false;
state note='';
state include_rows=true;
collection pools={schema:{region:'text',units:'number',enabled:'boolean'},capacity:3,rows:[{id:'east',values:{region:'East',units:2,enabled:true}},{id:'west',values:{region:'West',units:0,enabled:true}},{id:'north',values:{region:'North',units:3,enabled:false}}]};
derive rows=map(pools,p=>record({id:p.id,region:p.region,units:p.units,enabled:p.enabled,invalid:p.enabled && p.units<1}));
derive active=filter(rows,p=>p.enabled);
derive invalid=filter(rows,p=>p.invalid);
<Column>
  <Form title='Allocation request' submitLabel='Submit allocation' fields={[
    {name:'mode',value:advanced?'advanced':'standard',label:'Request mode'},
    {name:'note',value:note,label:'Advanced reason',when:advanced,required:true},
    {name:'allocations',value:map(active,p=>record({id:p.id,units:p.units})),label:'Selected allocations',when:include_rows,required:true,checks:[{valid:length(invalid)==0,message:concat('Allocations below one unit: ',length(invalid))}]}
  ]}>
    <Checkbox bind={advanced} label='Advanced request'/>
    <If when={advanced}>
      <Input bind={note} label='Advanced reason'/>
      <Button onClick={()=>setNote('Approved exception')}>Use reviewed reason</Button>
    </If>
    <Checkbox bind={include_rows} label='Include allocations'/>
    <If when={include_rows}>
      <For each={rows} capacity={3} keyField='id' as='pool'>
        <Row>
          <Column>
            <Text>{pool.region}</Text>
            <Value label='Units' value={pool.units}/>
            <If when={pool.invalid}><Text tone='danger'>Requires one unit</Text></If>
          </Column>
          <Button onClick={()=>update(pools,pool.id,{enabled:!pool.enabled})}>{pool.enabled?'Exclude':'Include'}</Button>
          <Button onClick={()=>update(pools,pool.id,{units:pool.units+1})}>Add unit</Button>
        </Row>
      </For>
    </If>
  </Form>
</Column>
