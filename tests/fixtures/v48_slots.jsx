state count = 10;
component Frame(title) {
  state count = 2;
  <Card title={title}>
    <Text>Frame: {count}</Text>
    <Button onClick={() => setCount(count + 1)}>Frame +</Button>
    <Row><Slot name="header"/></Row>
    <Divider/>
    <Slot/>
  </Card>
}
component Wrapper() {
  state count = 5;
  <Frame key="frame" title="Composed frame">
    <Fill name="header">
      <Text>Wrapper: {count}</Text>
      <Button onClick={() => setCount(count + 1)}>Wrapper +</Button>
    </Fill>
    <Slot/>
  </Frame>
}
<Wrapper key="outer">
  <Text>Document: {count}</Text>
  <Button onClick={() => setCount(count + 1)}>Document +</Button>
</Wrapper>
