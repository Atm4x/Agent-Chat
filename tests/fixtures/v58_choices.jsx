state view = 'balanced';
<Card title='Select a profiling strategy'>
  <Text tone='muted'>Choose one approach. The selected option remains local until you explicitly submit it.</Text>
  <ChoiceCards spec={{id:'profiling',title:'Available approaches',layout:'grid',binding:{mode:'single',var:'view'},options:[{id:'fast',title:'Quick check',description:'Use a compact sample to validate correctness and identify obvious regressions.'},{id:'balanced',title:'Balanced benchmark',description:'Compare paired workloads, report latency and allocation deltas.'},{id:'deep',title:'Full investigation',description:'Run extended profiles and inspect the underlying cost model.'}],submit_label:'Submit selection'}}/>
</Card>
