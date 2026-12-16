ui;
<Graphics width={620} height={300} centered={true}>
  <SceneLine repeat={8} from={[37+78*shape_index,55]} to={[76+156*floor(shape_index/2),98]}/>
  <SceneLine repeat={4} from={[76+156*shape_index,142]} to={[154+312*floor(shape_index/2),182]}/>
  <SceneLine repeat={2} from={[154+312*shape_index,226]} to={[310,254]}/>
  <SceneBlock repeat={8} at={[6+78*shape_index,12]} size={[62,43]}>d=1</SceneBlock>
  <SceneRect repeat={4} at={[32+156*shape_index,98]} size={[88,44]} radius={8} fill="#191d23" stroke="#657181"/>
  <SceneBlock repeat={2} at={[33+312*shape_index,182]} size={[242,44]} tone="warning">d = Ω(n)</SceneBlock>
  <SceneBlock at={[200,254]} size={[220,42]} tone="success">Итог: d ≤ 1</SceneBlock>
</Graphics>
