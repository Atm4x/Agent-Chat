ui;
<Graphics layout="dag" centered={true}>
  <SceneBlock id="q" repeat={4}>Q{shape_index+1}</SceneBlock>
  <SceneBlock id="derivative" tone="info">Единая производная D</SceneBlock>
  <SceneBlock id="result" tone="success">Глобальная поправка через W</SceneBlock>
  <SceneConnect from="q" to="derivative" tone="info"/>
  <SceneConnect from="derivative" to="result"/>
</Graphics>
