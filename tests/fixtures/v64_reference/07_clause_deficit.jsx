ui;
<Graphics width={620} height={280} centered={true}>
  <SceneBlock repeat={3} at={[33+205*shape_index,10]} size={[154,50]}>C{shape_index+1}</SceneBlock>
  <SceneLine repeat={3} from={[110+205*shape_index,65]} to={[110+205*shape_index,100]} arrowEnd={true}/>
  <SceneRect repeat={3} at={[18+205*shape_index,108]} size={[184,100]} radius={12} fill="#152b3c" stroke="#6399d6"/>
  <SceneCircle repeat={18} center={[53+205*floor(shape_index/6)+57*(shape_index%3),135+45*(floor(shape_index/3)%2)]} radius={9} tone="info"/>
  <SceneLabel repeat={3} at={[18+205*shape_index,211]} size={[184,30]}>d ≥ 1</SceneLabel>
  <SceneLabel at={[0,247]} size={[620,28]} weight={600}>Суммарный дефицит не уменьшается</SceneLabel>
</Graphics>
