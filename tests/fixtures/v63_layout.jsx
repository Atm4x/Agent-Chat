state compact = false;
state trackCount = 3;
state low = 30;
state high = 260;
state unrelated = false;
derive spacing = compact ? 4 : 16;
derive weight = compact ? 1 : 2;
derive edge = compact ? '#62d1b3' : '#78b6fa';
<Card title='Responsive layout'>
  <Row gap={spacing}>
    <Button onClick={()=>{setCompact(!compact);setTrackCount(compact ? 3 : 1);}}>Toggle density</Button>
    <Button onClick={()=>setLow(500)}>Invalid bounds</Button>
    <Button onClick={()=>setLow(30)}>Reset bounds</Button>
  </Row>
  <Box direction='row' gap={spacing} padding={spacing} background='panel' radius={12}>
    <Box flex={weight} minWidth={low} maxWidth={high} height={70} radius={8} background='info_soft' border={{color:edge,width:compact ? 2 : 1}}>
      <Text>Primary</Text>
    </Box>
    <Box flex={1} height={70} radius={8} background='success_soft'>
      <Text>Secondary</Text>
    </Box>
  </Box>
  <Grid columns={trackCount}>
    <Box height={46} radius={8} background='panel'><Text>One</Text></Box>
    <Box height={46} radius={8} background='panel'><Text>Two</Text></Box>
    <Box height={46} radius={8} background='panel'><Text>Three</Text></Box>
  </Grid>
  <Box direction='grid' minColumnWidth={compact ? 220 : 100} gap={spacing}>
    <Box height={34} radius={8} background='panel'><Text>A</Text></Box>
    <Box height={34} radius={8} background='panel'><Text>B</Text></Box>
    <Box height={34} radius={8} background='panel'><Text>C</Text></Box>
  </Box>
  <Column gap={spacing}><Text tone='muted'>Spacing: {spacing} pt</Text><Text>Columns: {trackCount}</Text></Column>
  <Checkbox bind={unrelated} label='Unrelated toggle'/>
</Card>
