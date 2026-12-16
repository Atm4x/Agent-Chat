state notes='';
state include=true;
state category='Candidate';
<Column>
  <Bars title='Signed latency change (µs)' items={[{label:'Measured difference with long descriptive label',value:-1234},{label:category,value:35},{label:'Control',value:1500}]}/>
  <Donut title='Illustrative cost distribution' items={[{label:'Compute',value:60},{label:'Memory',value:25},{label:'I/O',value:15}]}/>
  <Form title='Review options' submitLabel='Submit review' fields={[{var:'notes',required:true},{var:'include'}]}>
    <Input bind={notes} label='Review note' placeholder='Describe the result'/>
    <Switch bind={include} label='Include raw measurements' description='Attach the selected flag to the review.'/>
  </Form>
</Column>
