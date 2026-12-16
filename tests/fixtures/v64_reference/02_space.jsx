ui;
<Graphics width={620} height={270} centered={true}>
  <SceneCircle repeat={64} center={[28+25*(shape_index%8),24+25*floor(shape_index/8)]} radius={7} fill={shape_index%8>=2 && shape_index%8<=3 && floor(shape_index/8)>=2 && floor(shape_index/8)<=3 ? '#ce943f' : '#42ac86'}/>
  <SceneLabel at={[0,213]} size={[230,32]}>Кандидат A приобретён</SceneLabel>
  <SceneLine from={[238,111]} to={[312,111]} arrowEnd={true}/>
  <SceneBlock at={[330,18]} size={[272,88]} tone="success">Всё пространство достижимо</SceneBlock>
  <SceneBlock at={[330,135]} size={[272,88]} tone="warning">Отсутствует ровно класс A</SceneBlock>
  <SceneLabel at={[330,230]} size={[272,28]}>Остался один бит</SceneLabel>
</Graphics>
