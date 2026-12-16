ui;
<Card title="Recovery paths">
  <Graphics layout="dag" centered={true}>
    <SceneBlock id="input" tone="info" repeat={2}>Log shard {shape_index+1}</SceneBlock>
    <SceneBlock id="restore">Reconstruct materialized state</SceneBlock>
    <SceneBlock id="audit" tone="warning">Verify the reconstructed history against the independent receipts</SceneBlock>
    <SceneBlock id="publish" tone="success">Commit validated state</SceneBlock>
    <SceneConnect from="input" to="restore" tone="info"/>
    <SceneConnect from="restore" to="audit"/>
    <SceneConnect from="audit" to="publish"/>
    <SceneConnect from="input" to="audit" tone="warning"/>
  </Graphics>
</Card>
