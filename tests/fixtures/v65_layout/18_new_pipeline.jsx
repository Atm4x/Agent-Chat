ui;
<Graphics width={620} height={260} centered={true}>
  <SceneLayer><SceneBlock id="read" tone="info">Read</SceneBlock><SceneBlock id="parse" tone="info">Parse</SceneBlock></SceneLayer>
  <SceneLayer><SceneBlock id="validate" tone="warning">Validate</SceneBlock></SceneLayer>
  <SceneLayer><SceneBlock id="commit" tone="success">Commit</SceneBlock><SceneBlock id="reject" tone="danger">Reject</SceneBlock></SceneLayer>
  <SceneConnect from="read.right" to="parse.left"/>
  <SceneConnect from="parse" to="validate"/>
  <SceneConnect from="validate" to="commit" tone="success"/>
  <SceneConnect from="validate" to="reject" tone="danger"/>
</Graphics>
