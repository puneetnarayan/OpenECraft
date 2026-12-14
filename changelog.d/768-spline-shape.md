- **Spline shape:** *Insert › Graphics › Spline* draws a smooth curve through the
  clicked points (a centripetal Catmull-Rom curve), finished like a polyline. Its grips
  move the points it runs through, *Closed curve* in its properties closes it and a
  closed spline can be filled. It is written as Bézier curves in the PDF and SVG export
  and as a polyline along the curve in the DXF and DWG export. A spline is stored as a
  polyline or polygon: versions before this one show the straight lines through its
  points and keep only them when they save. Shapes of kinds a later version adds are
  now kept when a project is saved (#768).
