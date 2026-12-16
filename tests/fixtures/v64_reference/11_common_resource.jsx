ui;
<Graphics width={620} height={265} centered={true}>
  <ScenePolygon points={[[137,22],[38,196],[236,196]]} fill="#343b44"/>
  <SceneCircle repeat={3} center={[[137,38,236][shape_index],[22,196,196][shape_index]]} radius={15} fill="#73859a"/>
  <SceneLine from={[274,112]} to={[338,112]} arrowEnd={true} stroke="#cfd5df"/>
  <ScenePolygon points={[[483,22],[384,196],[582,196]]} fill="#152b3c" stroke="#6399d6"/>
  <SceneLine repeat={3} from={[483,138]} to={[[483,384,582][shape_index],[22,196,196][shape_index]]} tone="success"/>
  <SceneCircle repeat={3} center={[[483,384,582][shape_index],[22,196,196][shape_index]]} radius={15} tone="info"/>
  <SceneCircle center={[483,138]} radius={10} tone="success"/>
  <SceneLabel at={[0,220]} size={[274,35]}>Попарные связи</SceneLabel>
  <SceneLabel at={[346,220]} size={[274,35]}>Общий ресурс</SceneLabel>
</Graphics>
