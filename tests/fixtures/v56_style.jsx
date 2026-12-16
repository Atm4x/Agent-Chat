state report=record({title:'Latency comparison',baseline:12,candidate:8});
state threshold=15;
state note='';
state showDetails=true;
derive improvement=round(100*(report.baseline-report.candidate)/report.baseline);
derive within=report.candidate<=threshold;
derive status=within?'Within target':'Above target';
<Card title={report.title}>
  <Typography spec={{text:'Illustrative benchmark · lower latency is better',color:'muted',size:13}}/>
  <Box direction='grid' minColumnWidth={150} gap={12}>
    <Box background='panel' padding={14} radius={12} gap={4}>
      <Value label='Baseline' value={report.baseline} unit=' ms'/>
      <Typography spec={{text:'Reference run',color:'muted',size:11}}/>
    </Box>
    <Box background='panel' padding={14} radius={12} gap={4}>
      <Value label='Candidate' value={report.candidate} unit=' ms'/>
      <Typography spec={{text:'Optimized path',color:'muted',size:11}}/>
    </Box>
    <Box background='success_soft' padding={14} radius={12} gap={4}>
      <Value label='Latency reduction' value={improvement} unit='%' tone='success'/>
      <Typography spec={{text:'Relative to baseline',color:'muted',size:11}}/>
    </Box>
  </Box>
  <Section title='Relative latency'>
    <Box direction='grid' minColumnWidth={200} gap={16}>
      <Box gap={8}>
        <Progress label='Baseline · 12 ms' value={report.baseline} max={12}/>
      </Box>
      <Box gap={8}>
        <Progress label={concat('Candidate · ',concat(report.candidate,' ms'))} value={report.candidate} max={12}/>
      </Box>
    </Box>
  </Section>
  <Divider/>
  <Section title='Acceptance criteria'>
    <Slider label='Maximum latency (ms)' bind={threshold} min={4} max={20} step={1}/>
    <Box background={within?'success_soft':'danger_soft'} radius={12} padding={12} gap={6}>
      <Text tone='heading'>{status}</Text>
      <Text tone='muted'>Candidate: {report.candidate} ms · target: {threshold} ms</Text>
    </Box>
    <Input bind={note} label='Run note' placeholder={concat('Notes for ',report.title)}/>
    <Switch bind={showDetails} label='Show detail' description={showDetails?'Display the full comparison':'Display summary only'}/>
    {showDetails && <Table columns={['Run','Latency']} rows={[[ 'Baseline',report.baseline ],['Candidate',report.candidate]]} style='plain'/>}
  </Section>
  <Row>
    <Button onClick={()=>setThreshold(15)}>Reset target</Button>
    <Button tone='primary' onClick={()=>setReport(with_field(report,'candidate',6))}>Improve candidate</Button>
  </Row>
</Card>
