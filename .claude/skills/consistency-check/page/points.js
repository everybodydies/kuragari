// The points of one check. Everything here is an example: replace all of it.
window.CHECK = {
  // Where the browser keeps ticks and notes. New for each check, then never changed.
  id: "iphone-menus-2027-01",
  // The copied text starts with it: "iPhone menus picks: 1, 3".
  name: "iPhone menus",
  title: "3 places where the iPhone's menus differ",
  // What the pictures are.
  about: "“Now” is a real picture with made-up titles. “After” is a drawing on top of it, so its letters can look slightly different.",
  sections: [
    {
      name: "Most noticeable",
      points: [
        {
          // Keep the id when the text changes: ticks and notes hang on it.
          id: "resume",
          title: "“Resume” means two things in Downloads",
          now: "On a cover “Resume” plays. In Downloads it carries on the download.",
          suggestion: "“Resume Download” in Downloads, as on the desktop.",
          // One list for each row: file in img/, then a few words above it. A row with a single
          // picture shows what stays as it is, for comparison.
          pictures: [[["resume-now.jpg", "Now"], ["resume-after.jpg", "After (drawing)"]]],
        },
        {
          id: "again",
          title: "“Try Again” can look broken",
          now: "If a season in Discover can't load and you tap “Try Again”, nothing on the screen changes until the answer is there. On other pages the message goes away and grey blocks show that it is loading.",
          suggestion: "The same here.",
          // Only for a point that can't have a picture: the reason, for the reader. words can stand beside it.
          unseen: "This comes from the code and couldn't be shown. If you pick it, you get to see it before it goes in.",
        },
      ],
    },
    {
      name: "Only words",
      points: [
        {
          id: "words",
          title: "The same thing in different words",
          now: "Small, but together they make the app feel less finished.",
          suggestion: "One wording for each.",
          // Now, after.
          words: [["“Open Its Page” and “Open Details”", "“Open Details”, as on the desktop"]],
        },
      ],
    },
  ],
  // What was compared and needs nothing, in a sentence or two. "" leaves it out.
  fine: "Filter menus and swipes are the same everywhere.",
  // Smaller differences that aren't on the list, and what couldn't be judged. Also short, or "".
  left: "How smooth the animations are can't be seen on pictures.",
};
