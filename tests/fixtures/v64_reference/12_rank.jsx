state pairs=32;
<Card title="Гарантированное сокращение ранга">
  <Slider bind={pairs} label="Количество пар переменных" min={4} max={64}/>
  <Plot title="Верхняя граница log₂ ранга" domain={[0,pairs]} series={[{name:'Верхняя граница',value:2*pairs-x/2,color:'#6399d6'},{name:'Точный конечный ранг',value:x>=pairs ? 0 : 0/0,points:true,color:'#42ac86'}]} height={220}/>
  <Text tone="muted">Иллюстрация профиля и конечного ранга 1.</Text>
</Card>
