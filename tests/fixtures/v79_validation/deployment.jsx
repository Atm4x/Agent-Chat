state step='capacity';
state workers=6;
state note='';
state confirmed=false;
collection pools={schema:{free:'number'},capacity:2,rows:[{id:'east',values:{free:2}},{id:'west',values:{free:2}}]};
<Column>
  <Form title='Deployment request' submitLabel='Submit deployment' fields={[
    {name:'workers',value:workers,label:'Worker count',min:1,checks:[{valid:workers<=sum(map(pools,p=>p.free)),message:concat('Available workers: ',sum(map(pools,p=>p.free)))}]},
    {name:'note',value:note,label:'Change note',required:true},
    {name:'confirmed',value:confirmed,label:'Review confirmation',required:true}
  ]}>
    <Tabs bind={step}>
      <Tab label='1. Capacity' value='capacity'>
        <Value label='Requested workers' value={workers}/>
        <Button onClick={()=>setWorkers(4)}>Use four workers</Button>
        <Button onClick={()=>setWorkers(6)}>Use six workers</Button>
        <DataTable each={pools} columns={[{field:'id',label:'Pool'},{field:'free',label:'Free workers'}]}/>
      </Tab>
      <Tab label='2. Review' value='review'>
        <Input bind={note} label='Change note'/>
        <Button onClick={()=>setNote('Routine deployment')}>Use suggested note</Button>
        <Checkbox bind={confirmed} label='Confirm capacity review'/>
      </Tab>
    </Tabs>
  </Form>
  <Button onClick={()=>update(pools,'east',{free:1})}>Pool capacity decreased</Button>
  <Button onClick={()=>update(pools,'east',{free:2})}>Restore pool capacity</Button>
</Column>
