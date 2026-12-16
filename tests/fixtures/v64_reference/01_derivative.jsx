ui;
<Graphics width={620} height={260} centered={true}>
  <SceneLine repeat={4} from={[65+shape_index*163,65]} to={[310,118]} tone="info"/>
  <SceneBlock repeat={4} at={[8+shape_index*163,10]} size={[114,54]}>Q{shape_index+1}</SceneBlock>
  <SceneBlock at={[155,118]} size={[310,56]} tone="info">Единая производная D</SceneBlock>
  <SceneLine from={[310,174]} to={[310,196]} arrowEnd={true}/>
  <SceneBlock at={[96,198]} size={[428,50]} tone="success">Глобальная поправка через W</SceneBlock>
</Graphics>
