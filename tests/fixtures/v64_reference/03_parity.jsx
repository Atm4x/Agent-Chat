ui;
<Graphics width={620} height={175} centered={true}>
  <SceneRect repeat={13} at={[11+46*shape_index,10]} size={[36,55]} radius={7} fill={shape_index==3 || shape_index==7 || shape_index==10 ? '#318e70' : '#1c2129'}/>
  <SceneCurve from={[167,76]} control={[260,160]} to={[351,76]} tone="success"/>
  <SceneCurve from={[351,76]} control={[420,145]} to={[489,76]} tone="success"/>
  <SceneCurve from={[167,76]} control={[325,195]} to={[489,76]} tone="success"/>
  <SceneLabel at={[8,139]} size={[604,30]} weight={600}>Совместный паритет трёх переключений</SceneLabel>
</Graphics>
