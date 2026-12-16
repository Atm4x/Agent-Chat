ui;
<Graphics width={620} height={260} centered={true}>
  <SceneLayer><SceneBlock id="q" repeat={4}>Q{shape_index+1}</SceneBlock></SceneLayer>
  <SceneLayer><SceneBlock id="derivative" tone="info">Единая производная D</SceneBlock></SceneLayer>
  <SceneLayer><SceneBlock id="result" tone="success">Глобальная поправка через W</SceneBlock></SceneLayer>
  <SceneConnect from="q" to="derivative" tone="info"/>
  <SceneConnect from="derivative" to="result"/>
</Graphics>
