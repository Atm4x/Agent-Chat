ui;
<Graphics width={620} height={260} centered={true}>
  <ScenePolyline points={[[310,74],[310,100],[152,100],[152,123]]}/>
  <ScenePolyline points={[[310,100],[468,100],[468,123]]}/>
  <SceneBlock at={[180,8]} size={[260,66]}>Исходная задача T(n, m)</SceneBlock>
  <SceneBlock at={[10,124]} size={[284,90]} tone="info">Ранговая ветвь · T(n − 1, m) · один потомок</SceneBlock>
  <SceneBlock at={[326,124]} size={[284,90]} tone="success">Структурные ветви · T(n, m − nᵃ) · poly(n) потомков</SceneBlock>
  <ScenePolyline points={[[152,214],[152,231],[468,231],[468,214]]}/>
  <SceneLabel at={[10,232]} size={[600,25]} weight={600}>Два независимых ресурса</SceneLabel>
</Graphics>
