ui;
<Graphics width={620} height={320} centered={true}>
  <SceneLine repeat={6} from={[55+102*shape_index,58]} to={[310,115]} tone="info"/>
  <SceneBlock repeat={6} at={[12+102*shape_index,9]} size={[86,49]}>S{shape_index+1}</SceneBlock>
  <SceneBlock at={[104,115]} size={[412,50]} tone="info">Коллективное достижимое множество</SceneBlock>
  <ScenePolyline points={[[310,165],[310,184],[150,184],[150,200]]}/>
  <ScenePolyline points={[[310,184],[470,184],[470,200]]}/>
  <SceneRect repeat={2} at={[12+320*shape_index,200]} size={[276,84]} radius={10} fill={shape_index==0 ? '#142d23' : '#152b3c'} stroke={shape_index==0 ? '#42ac86' : '#6399d6'}/>
  <SceneCircle repeat={36} center={[44+320*floor(shape_index/18)+42*(shape_index%6),218+20*(floor(shape_index/6)%3)]} radius={5} fill={shape_index<18 ? '#42ac86' : shape_index==27 ? '#ce943f' : '#6399d6'}/>
  <SceneLabel at={[12,263]} size={[276,20]}>Полное пространство</SceneLabel>
  <SceneLabel at={[332,263]} size={[276,20]}>Один класс дыр</SceneLabel>
  <SceneLabel at={[0,290]} size={[620,28]} color="#42ac86" weight={600}>Глобальный дефект не увеличивается</SceneLabel>
</Graphics>
