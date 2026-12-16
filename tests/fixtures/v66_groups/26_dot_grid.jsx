ui;
<Graphics centered={true}>
  <SceneGroup repeat={64} columns={8} cellSize={[25,25]} gap={0}>
    <SceneCircle radius={7} fill={scene_index%8>=2 && scene_index%8<=3 && floor(scene_index/8)>=2 && floor(scene_index/8)<=3 ? '#ce943f' : '#42ac86'}/>
  </SceneGroup>
</Graphics>
