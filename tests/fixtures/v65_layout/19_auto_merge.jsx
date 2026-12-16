ui;
<Graphics layout="dag" centered={true}>
  <SceneBlock id="input" repeat={8}>d=1</SceneBlock>
  <SceneRect id="pairs" repeat={4} radius={8} fill="#191d23" stroke="#657181"/>
  <SceneBlock id="groups" repeat={2} tone="warning">d = Ω(n)</SceneBlock>
  <SceneBlock id="out" tone="success">Итог: d ≤ 1</SceneBlock>
  <SceneConnect from="input" to="pairs" arrowEnd={false}/>
  <SceneConnect from="pairs" to="groups" arrowEnd={false}/>
  <SceneConnect from="groups" to="out" arrowEnd={false}/>
</Graphics>
