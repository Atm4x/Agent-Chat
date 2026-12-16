state chosen='cpu';
state budget=12;
state options=[record({value:'cpu',label:'CPU baseline',ms:12,ram:2}),record({value:'gpu',label:'GPU batched',ms:4,ram:8}),record({value:'mixed',label:'Hybrid pipeline',ms:7,ram:4})];
derive visible=filter(options,r=>r.ms<=budget);
<Card title="Inference configuration">
  <Slider bind={budget} min={4} max={12} label="Latency budget (ms)"/>
  <Radio bind={chosen} options={visible} label="Execution backend"/>
  <Bars title="Latency (ms)" items={map(visible,r=>record({id:r.value,label:r.label,value:r.ms}))}/>
  <DataTable each={visible} capacity={3} keyField="value" columns={[{field:'label',label:'Backend'},{field:'ram',label:'Memory',unit:' GB'}]}/>
</Card>
