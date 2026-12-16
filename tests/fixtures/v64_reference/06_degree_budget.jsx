state d=8;
state removed=7;
state h=3;
derive extra=ceil(log(max(1,removed))/log(2));
derive ordinary=d+extra;
derive reduced=d+max(0,extra-h);
<Card title="Бюджет степени при слиянии">
  <Slider bind={d} label="Исходная степень d" min={1} max={20}/>
  <Slider bind={removed} label="Удалённых точек" min={1} max={64}/>
  <Slider bind={h} label="Размерность пересечения h" min={0} max={16}/>
  <Divider/>
  <Metrics items={[{label:'Обычная оценка',value:ordinary},{label:'Новая оценка',value:reduced,tone:'success'}]}/>
  <Text tone="muted">Пересечение компенсирует {min(extra,h)} единиц степени. Иллюстративная формула.</Text>
</Card>
