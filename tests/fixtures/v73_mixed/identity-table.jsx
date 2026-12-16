state query='';state sort='';state selected='';
collection runs=[{id:'recovery',values:{latency:12}},{id:'schema',values:{latency:4}},{id:'serving',values:{latency:8}}];
<Card title="Benchmark results">
  <Input bind={query} label="Find stage"/>
  <DataTable each={runs} query="query" sort="sort" selection="selected" columns={[{field:'id',label:'Stage'},{field:'latency',label:'Latency',unit:' ms'}]}/>
  <Text>Selected: {selected}</Text>
</Card>
