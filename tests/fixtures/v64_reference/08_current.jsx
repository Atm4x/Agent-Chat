ui;
<Graphics width={620} height={290} centered={true}>
  <SceneCurve repeat={5} from={[24,42+shape_index*11]} control1={[155,-28+shape_index*11]} control2={[180,125+shape_index*11]} to={[310,42+shape_index*11]} stroke="#6399d6" strokeWidth={1.5}/>
  <SceneCurve repeat={5} from={[310,42+shape_index*11]} control1={[435,-28+shape_index*11]} control2={[465,125+shape_index*11]} to={[596,42+shape_index*11]} stroke="#6399d6" strokeWidth={1.5}/>
  <SceneLabel at={[0,105]} size={[620,28]}>Осциллирующие взаимодействия</SceneLabel>
  <SceneLine from={[310,135]} to={[310,157]} arrowEnd={true}/>
  <SceneBlock at={[92,161]} size={[436,48]} tone="success">Положительный сохраняемый ток</SceneBlock>
  <SceneLine from={[310,210]} to={[310,232]} arrowEnd={true}/>
  <SceneBlock at={[92,236]} size={[436,48]}>Глобальная энергетическая оценка</SceneBlock>
</Graphics>
