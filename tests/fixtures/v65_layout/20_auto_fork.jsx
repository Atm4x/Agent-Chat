ui;
<Graphics layout="dag" centered={true}>
  <SceneBlock id="start">Исходная задача T(n, m)</SceneBlock>
  <SceneBlock id="rank" tone="info">Ранговая ветвь · T(n − 1, m)</SceneBlock>
  <SceneBlock id="struct" tone="success">Структурные ветви · T(n, m − nᵃ)</SceneBlock>
  <SceneBlock id="end">Два независимых ресурса</SceneBlock>
  <SceneConnect from="start" to="rank"/>
  <SceneConnect from="start" to="struct"/>
  <SceneConnect from="rank" to="end"/>
  <SceneConnect from="struct" to="end"/>
</Graphics>
