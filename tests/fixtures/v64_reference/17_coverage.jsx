ui;
<Column gap={6}>
  <Row><Text tone="muted">Обработаны новым потребителем</Text><Text>220 / 300</Text></Row>
  <SegmentBar height={18} segments={[{label:'Покрыты теоремой',value:220,color:'success'},{label:'Вне её условий',value:80,color:'muted'}]} legend={true}/>
</Column>
