# What readers write under the stories of Cayman News Service, with the stories.
job "dev-comments" {
  title      = "Reader comments for development"
  lang       = "en"
  domains    = ["caymannewsservice.com"]
  start_urls = ["https://caymannewsservice.com/comments/feed/"]

  # The feed has the latest comments, and links to the stories they are about.
  rule {
    id            = "feed"
    allow         = ["^/comments/feed/$"]
    content_types = ["xml"]
    extractor     = "comment"
  }

  # A long discussion goes on at /comment-page-2/.
  rule {
    id            = "stories"
    allow         = ["^/\\d{4}/\\d{2}/[^/?#]+/(comment-page-\\d+/)?$"]
    content_types = ["html"]
    extractors    = ["article", "comment"]
  }

  settings {
    page_limit  = 20
    depth_limit = 2
    delay       = "2s"
    per_host    = 1
  }
}
