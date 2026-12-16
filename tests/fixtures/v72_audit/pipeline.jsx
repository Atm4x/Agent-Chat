ui;
<Card title="Snapshot publication">
  <Graphics layout="dag">
    <SceneBlock id="snapshot" tone="info">Freeze the current snapshot</SceneBlock>
    <SceneBlock id="index">Check index consistency</SceneBlock>
    <SceneBlock id="receipt">Reconcile recovery receipts</SceneBlock>
    <SceneBlock id="review" tone="warning">Review exceptions before committing the new version</SceneBlock>
    <SceneBlock id="commit" tone="success">Commit validated state</SceneBlock>
    <SceneConnect from="snapshot" to="index"/>
    <SceneConnect from="snapshot" to="receipt"/>
    <SceneConnect from="index" to="review"/>
    <SceneConnect from="receipt" to="review"/>
    <SceneConnect from="review" to="commit"/>
  </Graphics>
</Card>
