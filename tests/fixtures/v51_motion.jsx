state expanded = false;
state other = 0;
derive span = expanded ? 240 : 100;
derive fade = expanded ? 0.6 : 1;
<Card title="Native motion">
  <Button onClick={() => setExpanded(!expanded)}>Toggle transition</Button>
  <Box widthPx={span} height={expanded ? 88 : 48}
       background={expanded ? "#397f79" : "#385b8f"}
       radius={expanded ? 24 : 6} opacity={fade} offset={[expanded ? 32 : 0, 0]}
       transition={{durationMs:400,easing:"linear",paintSpringMs:400}}/>
  <Button onClick={() => setOther(other + 1)}>Unrelated change</Button>
  <Text>Target width: {span}</Text>
</Card>
