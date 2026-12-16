ui;
<Graphics width={620} height={300} centered={true}>
  <SceneLayer gap={8}><SceneBlock id="input" repeat={8}>d=1</SceneBlock></SceneLayer>
  <SceneLayer><SceneRect id="pairs" repeat={4} radius={8} fill="#191d23" stroke="#657181"/></SceneLayer>
  <SceneLayer><SceneBlock id="groups" repeat={2} tone="warning">d = Ω(n)</SceneBlock></SceneLayer>
  <SceneLayer><SceneBlock id="out" tone="success">Итог: d ≤ 1</SceneBlock></SceneLayer>
  <SceneConnect from="input" to="pairs" arrowEnd={false}/>
  <SceneConnect from="pairs" to="groups" arrowEnd={false}/>
  <SceneConnect from="groups" to="out" arrowEnd={false}/>
</Graphics>
