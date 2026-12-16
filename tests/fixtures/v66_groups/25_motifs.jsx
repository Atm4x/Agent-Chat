ui;
<Graphics width={540} height={180} centered={true}>
  <SceneGroup repeat={3} columns={3} cellSize={[160,156]} gap={12} translate={[18,12]}>
    <SceneBlock id="in" at={[5,0]} size={[150,42]} tone="info">{concat('Input ',scene_index+1)}</SceneBlock>
    <SceneBlock id="out" at={[5,104]} size={[150,42]} tone="success">{concat('Output ',scene_index+1)}</SceneBlock>
    <SceneConnect from="in" to="out"/>
  </SceneGroup>
</Graphics>
