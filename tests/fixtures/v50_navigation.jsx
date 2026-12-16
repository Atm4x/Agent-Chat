state page = "a";
state slide = "a";
state expanded = false;
state events = 0;
state last = "";
<Column>
  <Tabs bind={page} onChange={(v,p)=>{setEvents(events+1);setLast(p);}}>
    <Tab label="First" value="a"><Text>First page</Text></Tab>
    <Tab label="Second" value="b"><Text>Second page</Text></Tab>
  </Tabs>
  <Carousel bind={slide} onChange={(v,p)=>{setEvents(events+1);setLast(v);}}>
    <Slide label="First slide" value="a"><Text>First slide content</Text></Slide>
    <Slide label="Second slide" value="b"><Text>Second slide content</Text></Slide>
  </Carousel>
  <Disclosure bind={expanded} title="Details" onChange={(v,p)=>{setEvents(events+1);setLast(v ? "open" : "closed");}}><Text>Details content</Text></Disclosure>
  <Text>{events} events: {last}</Text>
</Column>
