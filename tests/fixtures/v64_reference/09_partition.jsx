ui;
<Graphics width={620} height={242} centered={true}>
  <SceneRect repeat={4} at={[12,14+45*shape_index]} size={[216,38]} radius={8} fill="#152b3c"/>
  <SceneCircle repeat={16} center={[39+54*(shape_index%4),33+45*floor(shape_index/4)]} radius={9} tone="info"/>
  <SceneRect repeat={4} at={[392+54*shape_index,14]} size={[42,173]} radius={8} fill="#142d23"/>
  <SceneCircle repeat={16} center={[413+54*(shape_index%4),33+45*floor(shape_index/4)]} radius={9} tone="success"/>
  <SceneLine from={[253,98]} to={[366,98]} arrowEnd={true} stroke="#cfd5df"/>
  <SceneLine from={[366,102]} to={[253,102]} arrowEnd={true} stroke="#cfd5df"/>
  <SceneLabel at={[0,198]} size={[240,35]}>Строковое разбиение</SceneLabel>
  <SceneLabel at={[380,198]} size={[240,35]}>Столбцовое разбиение</SceneLabel>
</Graphics>
