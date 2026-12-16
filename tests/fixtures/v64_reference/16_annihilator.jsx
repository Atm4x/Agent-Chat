ui;
<Graphics width={620} height={280} centered={true}>
  <SceneRect at={[7,5]} size={[148,56]} radius={10} fill="#152b3c" stroke="#6399d6"/>
  <SceneRect at={[236,5]} size={[148,56]} radius={10} fill="#33281a" stroke="#ce943f"/>
  <SceneBlock repeat={8} at={[13+76*shape_index,12]} size={[65,42]}>U{shape_index+1}</SceneBlock>
  <SceneLine repeat={3} from={[[81,310,549][shape_index],[61,61,55][shape_index]]} to={[[81,310,549][shape_index],118]}/>
  <SceneBlock at={[7,118]} size={[148,76]} tone="info">Запас 0 · Насыщение</SceneBlock>
  <SceneBlock at={[236,118]} size={[148,76]} tone="warning">Запас 1 · Тесные блоки</SceneBlock>
  <SceneBlock at={[465,118]} size={[148,76]} tone="success">Запас ≥ 2 · Нет ограничений</SceneBlock>
  <SceneLine from={[81,194]} to={[225,232]}/>
  <SceneLine from={[310,194]} to={[310,232]}/>
  <SceneBlock at={[106,232]} size={[408,44]}>Точный глобальный аннулятор N</SceneBlock>
</Graphics>
