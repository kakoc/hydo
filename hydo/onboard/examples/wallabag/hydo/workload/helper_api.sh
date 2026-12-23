# wallabag's REST API, called with the curl of the php image. Client 1_hydoclientid and the
# admin wallabag/wallabag are created when the image is built (hydo/app-image/Dockerfile).
BASE=http://10.89.0.11:8000
C() { timeout 15 hydo-oci php curl -sS --connect-timeout 3 -m 12 "$@" 2>/dev/null; }
# OAuth2 password grant; prints the access token, nothing when it fails
token() {
  C -d grant_type=password -d client_id=1_hydoclientid -d client_secret=hydoclientsecret \
    -d username=wallabag -d password=wallabag $BASE/oauth/v2/token |
    sed -n 's/.*"access_token":"\([^"]*\)".*/\1/p'
}
